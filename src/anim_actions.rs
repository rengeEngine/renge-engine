//! Undo, redo and clipboard actions that belong to the open animation editor.

use crate::app::Editor;

impl Editor {
    fn active_anim_state_mut(&mut self) -> Option<&mut crate::anim_editor::state::EditorState> {
        if self.bee_animate_active() {
            return self
                .plugins
                .native_mut()
                .find_mut(crate::bee_animate::host::PLUGIN_ID)
                .and_then(|h| {
                    h.plugin
                        .as_any_mut()
                        .downcast_mut::<crate::bee_animate::host::BeeAnimatePlugin>()
                })
                .map(|b| &mut b.inner.state);
        }
        self.plugins
            .native_mut()
            .find_mut(crate::anim_editor::host::PLUGIN_ID)
            .and_then(|h| {
                h.plugin
                    .as_any_mut()
                    .downcast_mut::<crate::anim_editor::host::AnimationEditorPlugin>()
            })
            .map(|a| &mut a.state)
    }

    pub(crate) fn toggle_anim_world_space(&mut self) {
        if let Some(state) = self.active_anim_state_mut() {
            state.viewport_dragger.world_space = !state.viewport_dragger.world_space;
        }
    }

    pub(crate) fn anim_history_step(&mut self, is_undo: bool) {
        if self.bee_animate_active() {
            if let Some(hosted) = self
                .plugins
                .native_mut()
                .find_mut(crate::bee_animate::host::PLUGIN_ID)
            {
                if let Some(bee) = hosted
                    .plugin
                    .as_any_mut()
                    .downcast_mut::<crate::bee_animate::host::BeeAnimatePlugin>()
                {
                    let changed = if is_undo {
                        crate::anim_editor::history::undo(&mut bee.inner.state)
                    } else {
                        crate::anim_editor::history::redo(&mut bee.inner.state)
                    };
                    if changed {
                        bee.step_all(&mut self.game.doc, None);
                        self.info(if is_undo { "Undo: Clip Editor+" } else { "Redo: Clip Editor+" });
                    } else {
                        self.warn(if is_undo { "Nothing to undo" } else { "Nothing to redo" });
                    }
                }
            }
            return;
        }
        if let Some(hosted) = self
            .plugins
            .native_mut()
            .find_mut(crate::anim_editor::host::PLUGIN_ID)
        {
            if let Some(anim) = hosted
                .plugin
                .as_any_mut()
                .downcast_mut::<crate::anim_editor::host::AnimationEditorPlugin>()
            {
                let changed = if is_undo {
                    crate::anim_editor::history::undo(&mut anim.state)
                } else {
                    crate::anim_editor::history::redo(&mut anim.state)
                };
                if changed {
                    anim.step_rig(&mut self.game.doc);
                    self.info(if is_undo { "Undo: Animation" } else { "Redo: Animation" });
                } else {
                    self.warn(if is_undo { "Nothing to undo" } else { "Nothing to redo" });
                }
            }
        }
    }

    /// Routes Studio `copy` / `cut` / `paste` / `delete` shortcuts to the active
    /// Animation Editor (`BeeAnimate` or stock `Clip Editor`) so pressing `Delete`
    /// or `Ctrl+X` deletes/cuts keyframes instead of deleting the rig from Workspace.
    pub(crate) fn anim_editor_edit_action(&mut self, action: &str) {
        let apply = |state: &mut crate::anim_editor::state::EditorState| -> bool {
            let has_kf = !crate::anim_editor::state::is_selection_empty(&state.selected_keyframes);
            let has_ev = !state.selected_events.is_empty();
            match action {
                "copy" => {
                    if has_kf {
                        crate::anim_editor::ops::copy_selected_keyframes(state);
                    } else if has_ev {
                        crate::anim_editor::events::copy_selected_events(state);
                    }
                    false
                }
                "cut" => {
                    let mut stepped = false;
                    if has_kf {
                        crate::anim_editor::ops::copy_selected_keyframes(state);
                        crate::anim_editor::ops::delete_selected_keyframes(state);
                        stepped = true;
                    } else if has_ev {
                        crate::anim_editor::events::copy_selected_events(state);
                        crate::anim_editor::events::delete_selected_events(state);
                        stepped = true;
                    }
                    stepped
                }
                "paste" | "paste_into" => {
                    let tick = state.playback.playhead;
                    match state.clipboard {
                        crate::anim_editor::state::Clipboard::Events(_) => {
                            crate::anim_editor::events::paste_events(state, tick);
                            true
                        }
                        crate::anim_editor::state::Clipboard::Empty => false,
                        _ => {
                            crate::anim_editor::ops::paste_keyframes(state, tick);
                            true
                        }
                    }
                }
                "delete" => {
                    let mut stepped = false;
                    if has_kf {
                        crate::anim_editor::ops::delete_selected_keyframes(state);
                        stepped = true;
                    }
                    if has_ev {
                        crate::anim_editor::events::delete_selected_events(state);
                        stepped = true;
                    }
                    stepped
                }
                _ => false,
            }
        };

        if self.bee_animate_active() {
            if let Some(hosted) = self
                .plugins
                .native_mut()
                .find_mut(crate::bee_animate::host::PLUGIN_ID)
            {
                if let Some(bee) = hosted
                    .plugin
                    .as_any_mut()
                    .downcast_mut::<crate::bee_animate::host::BeeAnimatePlugin>()
                {
                    if apply(&mut bee.inner.state) {
                        bee.step_all(&mut self.game.doc, None);
                    }
                }
            }
            return;
        }
        if let Some(hosted) = self
            .plugins
            .native_mut()
            .find_mut(crate::anim_editor::host::PLUGIN_ID)
        {
            if let Some(anim) = hosted
                .plugin
                .as_any_mut()
                .downcast_mut::<crate::anim_editor::host::AnimationEditorPlugin>()
            {
                if apply(&mut anim.state) {
                    anim.step_rig(&mut self.game.doc);
                }
            }
        }
    }
}
