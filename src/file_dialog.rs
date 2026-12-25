//! Native file dialogs that don't block the UI thread.
//!
//! rfd's blocking `FileDialog` stalls the event loop for as long as the
//! dialog is open, so the window stops answering the compositor's pings and
//! the desktop offers to kill renge ("renge is not responding:
//! Terminate / Wait"). Here the dialog is rfd's `AsyncFileDialog`, created
//! on the UI thread (macOS needs that) and awaited on a worker thread; the
//! app keeps drawing and picks the answer up with [`Dialogs::poll`].

use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};


use rbx_dom_weak::types::Ref;

/// What the chosen path is for.
#[derive(Clone, Debug, PartialEq)]
pub enum Purpose {
    OpenPlace,
    OpenFolder,
    SaveAs,
    SaveScript { document: u64, script: Ref },
    InsertModel,
    /// The selection when the dialog opened.
    SaveSelection { selection: Vec<Ref>, document: u64 },
    ExportBundle { selection: Vec<Ref>, document: u64 },
    ExportObj { selection: Vec<Ref>, document: u64 },
    ExportGltf { selection: Vec<Ref>, document: u64 },
    /// Explorer > Save / Export > Export Audio/Image/Mesh/Animation raw file.
    ExportAssetFile { uri: String, unwrap_decal: bool },
    /// Plugins > Save as Local Plugin: the selection when the dialog opened.
    SaveLocalPlugin(Vec<Ref>),
    /// Plugins > Import Local Plugin(s) on Web: `.lua`/`.luau`/`.rengem`/`.rengemx`.
    ImportLocalPlugins,
    /// Save as Project Folder: the "Create in" folder.
    ProjectParent,
    /// File > Import Animation (src/custom_assets_ui.rs).
    ImportAnimation,
    /// New Material: a picture for one of its maps.
    MaterialPicture(usize),
    /// File > Export Game: the icon, and the folder to export into.
    ExportIcon,
    ExportGame,
    /// … and Renge Engine for another system.
    ExportPlayer(crate::export_players::Platform),
    /// Terrain Editor > Import: a heightmap (true) or colormap image.
    TerrainImage { height: bool },
    /// File Sync: the project to attach.
    FileSyncProject,
    /// Asset Manager > Import: one or more local files to import/upload.
    AssetManagerImport,
    /// Start Page > Open a Template > Edit: a place file to add as a template.
    TemplateAdd,
    /// … an image for one of the person's templates (by key).
    TemplateThumb(String),
    /// … another place file for one of the person's templates.
    TemplateReplace(String),
    /// A modular native plugin's file picker / save dialog (routed back to
    /// `NativePlugin::on_file_dialog(tag, path, ctx)`).
    NativePlugin { plugin_id: String, tag: String },
    /// Experience Settings > Basic Info > Upload Game Icon.
    GameSettingsIcon,
    /// Experience Settings > Basic Info > Add Screenshot.
    GameSettingsThumbnail,
    /// AI Assistant > Attach photo(s) or text/code file(s) to the prompt.
    AssistantAttach,
    /// AI Generator > Attach a reference image for 3D Mesh / Procedural / Texture generation.
    GeneratorImage,
}

pub enum Kind {
    PickFile,
    PickFolder,
    SaveFile,
}

#[derive(Default)]
pub struct Dialogs {
    pending: Option<(Purpose, Receiver<Option<PathBuf>>)>,
    pending_multi: Option<(Purpose, Receiver<Vec<PathBuf>>)>,
    /// Repainted when a dialog closes (the UI may be idle meanwhile).
    pub ctx: Option<egui::Context>,
}

impl Dialogs {
    pub fn new(ctx: egui::Context) -> Self {
        Self {
            pending: None,
            pending_multi: None,
            ctx: Some(ctx),
        }
    }

    /// A dialog is open.
    pub fn busy(&self) -> bool {
        self.pending.is_some() || self.pending_multi.is_some()
    }

    /// Returns true if a single-file dialog is currently pending for `purpose`.
    pub fn pending_is(&self, purpose: &Purpose) -> bool {
        self.pending.as_ref().is_some_and(|(p, _)| p == purpose)
    }

    #[cfg(test)]
    pub(crate) fn inject_pending_for_test(
        &mut self,
        purpose: Purpose,
        rx: Receiver<Option<PathBuf>>,
    ) {
        self.pending = Some((purpose, rx));
    }

    /// Opens `dialog`; false (and nothing happens) while another is open.
    pub fn start(&mut self, purpose: Purpose, dialog: rfd::AsyncFileDialog, kind: Kind) -> bool {
        if self.busy() {
            return false;
        }
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        type Fut = std::pin::Pin<Box<dyn std::future::Future<Output = Option<rfd::FileHandle>> + Send>>;
        let fut: Fut = match kind {
            Kind::PickFile => Box::pin(dialog.pick_file()),
            Kind::PickFolder => Box::pin(dialog.pick_folder()),
            Kind::SaveFile => Box::pin(dialog.save_file()),
        };
        let spawned = std::thread::Builder::new().name("file-dialog".into()).spawn(move || {
            let path = pollster::block_on(fut).map(|h| h.path().to_path_buf());
            let _ = tx.send(path);
            if let Some(c) = ctx {
                c.request_repaint();
            }
        });
        if spawned.is_err() {
            return false;
        }
        self.pending = Some((purpose, rx));
        true
    }


    /// Opens a multi-file picker dialog.
    pub fn start_multi(&mut self, purpose: Purpose, dialog: rfd::AsyncFileDialog) -> bool {
        if self.busy() {
            return false;
        }
        let (tx, rx) = channel();
        let ctx = self.ctx.clone();
        let spawned = std::thread::Builder::new().name("file-dialog-multi".into()).spawn(move || {
            let paths = pollster::block_on(dialog.pick_files())
                .map(|hs| hs.into_iter().map(|h| h.path().to_path_buf()).collect())
                .unwrap_or_default();
            let _ = tx.send(paths);
            if let Some(c) = ctx {
                c.request_repaint();
            }
        });
        if spawned.is_err() {
            return false;
        }
        self.pending_multi = Some((purpose, rx));
        true
    }






    /// The finished dialog's purpose and path (None: cancelled).
    pub fn poll(&mut self) -> Option<(Purpose, Option<PathBuf>)> {
        let (_, rx) = self.pending.as_ref()?;
        let path = match rx.try_recv() {
            Ok(p) => p,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => None,
        };
        self.pending.take().map(|(purpose, _)| (purpose, path))
    }

    /// The finished multi-file dialog's purpose and chosen paths (empty: cancelled).
    pub fn poll_multi(&mut self) -> Option<(Purpose, Vec<PathBuf>)> {
        let (_, rx) = self.pending_multi.as_ref()?;
        let paths = match rx.try_recv() {
            Ok(p) => p,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Vec::new(),
        };
        self.pending_multi.take().map(|(purpose, _)| (purpose, paths))
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poll_hands_back_purpose_and_path_once() {
        let mut d = Dialogs::default();
        let (tx, rx) = channel();
        d.pending = Some((Purpose::SaveAs, rx));
        assert!(d.busy() && d.pending_is(&Purpose::SaveAs) && !d.pending_is(&Purpose::OpenPlace) && d.poll().is_none(), "still open");
        tx.send(Some(PathBuf::from("/tmp/x.renge"))).unwrap();
        assert_eq!(d.poll(), Some((Purpose::SaveAs, Some(PathBuf::from("/tmp/x.renge")))));
        assert!(!d.busy() && !d.pending_is(&Purpose::SaveAs) && d.poll().is_none());
        // A worker that died counts as cancelled.
        let (tx, rx) = channel::<Option<PathBuf>>();
        d.pending = Some((Purpose::OpenPlace, rx));
        drop(tx);
        assert_eq!(d.poll(), Some((Purpose::OpenPlace, None)));
    }

    #[test]
    fn poll_multi_hands_back_purpose_and_paths_once() {
        let mut d = Dialogs::default();
        let (tx, rx) = channel();
        d.pending_multi = Some((Purpose::AssetManagerImport, rx));
        assert!(d.busy() && d.poll_multi().is_none(), "still open");
        let files = vec![PathBuf::from("/tmp/a.png"), PathBuf::from("/tmp/b.rengem")];
        tx.send(files.clone()).unwrap();
        assert_eq!(d.poll_multi(), Some((Purpose::AssetManagerImport, files)));
        assert!(!d.busy() && d.poll_multi().is_none());
        let (tx, rx) = channel::<Vec<PathBuf>>();
        d.pending_multi = Some((Purpose::AssetManagerImport, rx));
        drop(tx);
        assert_eq!(d.poll_multi(), Some((Purpose::AssetManagerImport, Vec::new())));
    }
}
