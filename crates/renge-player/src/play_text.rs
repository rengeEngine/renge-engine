//! Text chat between the sides of a Play session (TextChatService and the
//! legacy chat; what they do with a message is in renge-engine's
//! players_chat). A client's messages go to the server: in this process, or
//! over the connection as `GuestAction::Text`. The host alone decides who
//! wrote one (the player of the slot it came in on), whether it is too many,
//! and who gets it; they get it in this process or in `Update::text`.
use super::*;
use renge_engine::runtime::domains::players_chat::{self as pc, Incoming, Outgoing};

impl Game {
    /// Host: what the clients in this process sent.
    pub(super) fn host_text(&mut self) {
        let Some((count, active)) = self.play.as_ref().map(|s| (s.client_count, s.active_client)) else { return };
        for idx in 0..count {
            self.swap_client(idx);
            let out = self.with_side(Side::Client, |rt, _, _| pc::take_outgoing(&rt.lua)).unwrap_or_default();
            for mut m in out {
                if let Some(channel) = m.channel {
                    m.channel = self.play.as_ref().and_then(|s| s.map.c2s.get(&channel).copied());
                    if m.channel.is_none() {
                        continue;
                    }
                }
                self.say(m);
            }
        }
        self.swap_client(active);
    }

    /// Guest: what this client sent, to go to the host.
    pub(super) fn guest_text(&mut self, actions: &mut Vec<super::network::wire::GuestAction>) {
        let out = self.with_side(Side::Client, |rt, _, _| pc::take_outgoing(&rt.lua)).unwrap_or_default();
        for mut m in out {
            if let Some(channel) = m.channel {
                m.channel = self.play.as_ref().and_then(|s| s.map.c2s.get(&channel).copied());
                if m.channel.is_none() {
                    continue; // (a channel only this client has)
                }
            }
            actions.push(super::network::wire::GuestAction::Text(m));
        }
    }

    /// Host: a message came in from the connected player whose slot is in
    /// front.
    pub(super) fn peer_text(&mut self, mut m: Outgoing) {
        if let Some(channel) = m.channel {
            m.channel = self.play.as_ref().and_then(|s| s.map.c2s.get(&channel).copied());
            let known = m.channel.and_then(|c| self.doc.class_of(c)).is_some_and(|c| c == "TextChannel");
            if !known {
                return;
            }
        }
        self.say(m);
    }

    /// Host: the player of the client in front says `m` (its channel is the
    /// server's).
    fn say(&mut self, m: Outgoing) {
        let Some(s) = self.play.as_mut() else { return };
        let (player, now, from) = (s.player, s.time, s.active_client);
        let Some(Variant::Int64(user)) = self.doc.prop(player, "UserId") else { return };
        if !s.game.text_budget.take(now) {
            let id = m.id.chars().take(64).collect();
            let refused = Incoming {
                kind: "flood".into(),
                channel: m.channel,
                sender: user,
                text: String::new(),
                raw_text: String::new(),
                metadata: String::new(),
                id,
            };
            self.give(from, refused);
            return;
        }
        let Some((to, message)) = self.with_side(Side::Server, |rt, _, _| {
            let result = pc::server_receive(&rt.lua, player, user, m.channel, &m);
            rt.dispatch();
            result
        }) else {
            return;
        };
        if to.is_empty() {
            return;
        }
        let count = self.play.as_ref().map_or(0, |s| s.client_count);
        for idx in 0..count {
            self.swap_client(idx);
            let listener = self.play.as_ref().and_then(|s| self.doc.prop(s.player, "UserId"));
            if matches!(listener, Some(Variant::Int64(id)) if to.contains(&id)) {
                self.give(idx, message.clone());
            }
        }
        self.swap_client(from);
    }

    /// Host: hands a message (its channel still the server's) to client
    /// `idx`, which is in front.
    fn give(&mut self, idx: usize, mut m: Incoming) {
        let Some(s) = self.play.as_mut().filter(|s| s.active_client == idx) else { return };
        if let Some(channel) = m.channel {
            m.channel = s.map.s2c.get(&channel).copied();
            if m.channel.is_none() {
                return;
            }
        }
        let peer = s.client.as_mut().and_then(|c| c.world.as_mut()).and_then(|w| w.play_peer.as_mut());
        match peer {
            Some(peer) if peer.text.len() < mech::TEXT_CHAT_QUEUE => peer.text.push(m),
            Some(_) => {}
            None => {
                self.with_side(Side::Client, |rt, _, _| {
                    pc::client_receive(&rt.lua, &m);
                    rt.dispatch();
                });
            }
        }
    }

    /// Guest: messages from the host (their channels are the host's Refs).
    pub(super) fn receive_text(&mut self, messages: Vec<Incoming>) {
        self.with_side(Side::Client, |rt, _, map| {
            for mut m in messages {
                if let Some(channel) = m.channel {
                    m.channel = map.s2c.get(&channel).copied();
                    if m.channel.is_none() {
                        continue;
                    }
                }
                pc::client_receive(&rt.lua, &m);
                rt.dispatch();
            }
        });
    }
}
