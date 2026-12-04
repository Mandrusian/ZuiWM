//! Grabbing shortcuts and carrying them out.
use super::{Res, Wm};
use crate::keys::{Action, SUPER, SUPER_L};
use std::process::Command;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;

/// Caps Lock and Num Lock must not stop a shortcut from matching.
const LOCKS: [u16; 4] = [0, 2, 16, 18];

impl Wm {
    pub(super) fn grab_keys(&mut self) -> Res {
        let setup = self.conn.setup();
        let (min, count) = (setup.min_keycode, setup.max_keycode - setup.min_keycode + 1);
        let map = self.conn.get_keyboard_mapping(min, count)?.reply()?;
        self.conn.ungrab_key(0u8, self.root, ModMask::ANY)?;
        self.keys.clear();
        for (mods, sym, action) in crate::keys::bindings(&self.config.keys) {
            let per = usize::from(map.keysyms_per_keycode).max(1);
            let Some(i) = map.keysyms.chunks(per).position(|k| k.first() == Some(&sym)) else { continue };
            let code = min + i as u8;
            for lock in LOCKS {
                self.conn.grab_key(false, self.root, ModMask::from(mods | lock), code, GrabMode::ASYNC, GrabMode::ASYNC)?;
            }
            if sym == SUPER_L {
                self.super_code = code;
            }
            self.keys.insert((mods, code), action);
        }
        Ok(())
    }

    pub(super) fn key_press(&mut self, e: KeyPressEvent) -> Res {
        let mods = u16::from(e.state) & !18 & 0xff;
        if e.detail == self.super_code && mods & !SUPER == 0 {
            // A tap only counts if nothing else happens before the release.
            self.super_tap = true;
            return Ok(());
        }
        self.super_tap = false;
        match self.keys.get(&(mods, e.detail)) {
            Some(&action) => self.act(action),
            None => Ok(()),
        }
    }

    pub(super) fn key_release(&mut self, e: KeyReleaseEvent) -> Res {
        if e.detail == self.super_code && std::mem::take(&mut self.super_tap) {
            if let Some(&action) = self.keys.get(&(0, self.super_code)) {
                return self.act(action);
            }
        }
        Ok(())
    }

    fn act(&mut self, action: Action) -> Res {
        let focused = self.model.focused();
        match (action, focused) {
            (Action::Terminal, _) => self.launch(std::slice::from_ref(&self.config.terminal)),
            (Action::Menu, _) => return self.toggle_menu(),
            (Action::Quit, _) => self.quit = true,
            (Action::CycleFocus, _) => self.model.cycle(),
            (Action::Workspace(n), _) => self.model.switch(n),
            (Action::SendTo(n), Some(w)) => self.model.send_to(w, n),
            (Action::Close, Some(w)) => return self.close(w),
            (Action::Maximize, Some(w)) => self.model.toggle_maximize(w),
            (Action::Minimize, Some(w)) => self.model.minimize(w),
            (_, None) => {}
        }
        self.apply()
    }

    /// Starts a program without a shell. Failure is reported, never fatal.
    pub(super) fn launch(&self, argv: &[String]) {
        let Some((program, args)) = argv.split_first() else { return };
        match Command::new(program).args(args).spawn() {
            Ok(mut child) => {
                std::thread::spawn(move || child.wait());
            }
            Err(e) => eprintln!("zuiwm: cannot start {program}: {e}"),
        }
    }
}
