use std::{
    cell::RefCell,
    io,
    ptr::{null, null_mut, without_provenance},
    sync::mpsc,
    thread::{self, JoinHandle},
};

use anyhow::{Context, Result};
use tokio::sync::{mpsc::UnboundedSender, watch};
use windows_sys::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_SETVERSION,
                NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, Shell_NotifyIconW,
            },
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

use super::{Action, CHOICES, Privacy};
use crate::settings::Visibility;

const CALLBACK: u32 = WM_APP + 1;
const SHUTDOWN: u32 = WM_APP + 2;
const KEY_SELECT: u32 = NIN_SELECT | 1;

pub(super) struct Tray {
    window: isize,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Tray {
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take()
            && (thread.is_finished()
                || unsafe { PostMessageW(self.window as HWND, SHUTDOWN, 0, 0) } != 0)
        {
            let _ = thread.join();
        }
    }
}

thread_local! {
    static ICON: RefCell<Option<Icon>> = const { RefCell::new(None) };
}

pub(super) fn start(
    tx: UnboundedSender<Action>,
    privacy: watch::Receiver<Privacy>,
) -> Result<Tray> {
    let (ready, initialized) = mpsc::channel();
    let thread = thread::Builder::new().name("tray".into()).spawn(move || {
        let icon = match Icon::new(tx, privacy) {
            Ok(icon) => icon,
            Err(error) => {
                let _ = ready.send(Err(error));
                return;
            }
        };
        let window = icon.data.hWnd as isize;
        ICON.set(Some(icon));
        if ready.send(Ok(window)).is_ok() {
            let mut msg = MSG::default();
            unsafe {
                while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }
        drop(ICON.take());
    })?;
    Ok(Tray {
        window: initialized
            .recv()
            .context("Tray thread stopped during startup")??,
        thread: Some(thread),
    })
}

fn check(success: bool) -> Result<()> {
    if !success {
        return Err(io::Error::last_os_error().into());
    }
    Ok(())
}

fn load_icon() -> Result<HICON> {
    let instance = unsafe { GetModuleHandleW(null()) };
    check(!instance.is_null())?;
    let icon = unsafe {
        LoadImageW(
            instance,
            without_provenance(1),
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_DEFAULTCOLOR,
        )
    };
    check(!icon.is_null()).context("Loading the embedded tray icon")?;
    Ok(icon)
}

struct Icon {
    data: NOTIFYICONDATAW,
    taskbar_created: u32,
    tx: UnboundedSender<Action>,
    privacy: watch::Receiver<Privacy>,
}

impl Icon {
    fn new(tx: UnboundedSender<Action>, privacy: watch::Receiver<Privacy>) -> Result<Self> {
        let instance = unsafe { GetModuleHandleW(null()) };
        let class = WNDCLASSW {
            hInstance: instance,
            lpszClassName: w!("StarPresenceTray"),
            lpfnWndProc: Some(window_proc),
            ..Default::default()
        };
        check(unsafe { RegisterClassW(&class) } != 0).context("Registering the tray window")?;
        // Explorer broadcasts TaskbarCreated only to top-level windows.
        let window = unsafe {
            CreateWindowExW(
                0,
                class.lpszClassName,
                w!("Star Presence"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null(),
            )
        };
        let mut icon = Self {
            data: NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: window,
                uID: 1,
                uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP,
                uCallbackMessage: CALLBACK,
                ..Default::default()
            },
            taskbar_created: 0,
            tx,
            privacy,
        };
        check(!window.is_null()).context("Creating the tray window")?;
        icon.taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        check(icon.taskbar_created != 0).context("Registering for Explorer restarts")?;
        icon.data.hIcon = load_icon()?;
        let mut tip = [0; 128];
        for (slot, unit) in tip.iter_mut().zip("Star Presence".encode_utf16()) {
            *slot = unit;
        }
        icon.data.szTip = tip;
        icon.data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        icon.add()?;
        Ok(icon)
    }

    fn add(&self) -> Result<()> {
        check(unsafe { Shell_NotifyIconW(NIM_ADD, &self.data) } != 0)
            .context("Adding Star Presence to the notification area")?;
        unsafe { Shell_NotifyIconW(NIM_SETVERSION, &self.data) };
        Ok(())
    }

    fn notify(&self, event: u32) {
        let action = match event {
            WM_LBUTTONDBLCLK | KEY_SELECT => Action::Settings,
            WM_CONTEXTMENU => {
                let current = *self.privacy.borrow();
                match Menu::new(current).and_then(|menu| menu.show(self.data.hWnd)) {
                    Ok(Some(action)) => action,
                    Ok(None) => return,
                    Err(error) => {
                        eprintln!("Could not open tray menu ({error:#})");
                        return;
                    }
                }
            }
            _ => return,
        };
        let _ = self.tx.send(action);
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        unsafe {
            if !self.data.hIcon.is_null() {
                Shell_NotifyIconW(NIM_DELETE, &self.data);
                DestroyIcon(self.data.hIcon);
            }
            if !self.data.hWnd.is_null() {
                DestroyWindow(self.data.hWnd);
            }
            UnregisterClassW(w!("StarPresenceTray"), GetModuleHandleW(null()));
        }
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == SHUTDOWN {
        unsafe {
            EndMenu();
            PostQuitMessage(0);
        }
        return 0;
    }
    let handled = ICON.with_borrow(|slot| {
        let Some(icon) = slot else { return false };
        if msg == WM_CLOSE {
            let _ = icon.tx.send(Action::Quit);
        } else if msg == CALLBACK {
            icon.notify(notification_event(lp));
        } else if msg == icon.taskbar_created {
            if let Err(error) = icon.add() {
                eprintln!("Could not restore the tray icon ({error:#})");
            }
        } else {
            return false;
        }
        true
    });
    if handled {
        return 0;
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

fn notification_event(lp: LPARAM) -> u32 {
    // Legacy shells send just WM_RBUTTONUP. Version 4 includes the icon ID
    // in the high word and sends a separate WM_CONTEXTMENU for that click.
    if lp as u32 == WM_RBUTTONUP {
        WM_CONTEXTMENU
    } else {
        lp as u32 & 0xffff
    }
}

struct Menu {
    root: HMENU,
    actions: Vec<Action>,
}

impl Menu {
    fn new(privacy: Privacy) -> Result<Self> {
        let root = unsafe { CreatePopupMenu() };
        check(!root.is_null())?;
        let mut menu = Self {
            root,
            actions: Vec::new(),
        };
        menu.item(root, "Open settings", Action::Settings, false)?;
        menu.separator()?;
        menu.item(root, "Redact both", Action::Both(Visibility::Redact), false)?;
        menu.item(root, "Hide both", Action::Both(Visibility::Hide), false)?;
        menu.group("Ship", privacy.ship, Action::Ship)?;
        menu.group("Location", privacy.location, Action::Location)?;
        menu.separator()?;
        menu.item(root, "Quit", Action::Quit, false)?;
        Ok(menu)
    }

    fn item(&mut self, parent: HMENU, label: &str, action: Action, checked: bool) -> Result<()> {
        let text: Vec<_> = label.encode_utf16().chain([0]).collect();
        self.actions.push(action);
        let flags = if checked { MF_CHECKED } else { MF_STRING };
        check(unsafe { AppendMenuW(parent, flags, self.actions.len(), text.as_ptr()) } != 0)
    }

    fn separator(&self) -> Result<()> {
        check(unsafe { AppendMenuW(self.root, MF_SEPARATOR, 0, null()) } != 0)
    }

    fn group(
        &mut self,
        label: &str,
        selected: Visibility,
        action: fn(Visibility) -> Action,
    ) -> Result<()> {
        let submenu = unsafe { CreatePopupMenu() };
        check(!submenu.is_null())?;
        let text: Vec<_> = label.encode_utf16().chain([0]).collect();
        if unsafe { AppendMenuW(self.root, MF_POPUP, submenu as usize, text.as_ptr()) } == 0 {
            let error = io::Error::last_os_error();
            unsafe { DestroyMenu(submenu) };
            return Err(error.into());
        }
        for (label, value) in CHOICES {
            self.item(submenu, label, action(value), selected == value)?;
        }
        Ok(())
    }

    fn show(&self, owner: HWND) -> Result<Option<Action>> {
        let mut cursor = POINT::default();
        let command = unsafe {
            check(GetCursorPos(&mut cursor) != 0)?;
            SetForegroundWindow(owner);
            let id = TrackPopupMenu(
                self.root,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
                cursor.x,
                cursor.y,
                0,
                owner,
                null(),
            );
            // Allow the next click to reopen a dismissed notification menu.
            PostMessageW(owner, WM_NULL, 0, 0);
            id
        };
        if command == 0 {
            return Ok(None);
        }
        Ok(self.actions.get(command as usize - 1).copied())
    }
}

impl Drop for Menu {
    fn drop(&mut self) {
        unsafe { DestroyMenu(self.root) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_embedded_notification_icon() {
        let icon = load_icon().unwrap();
        assert_ne!(unsafe { DestroyIcon(icon) }, 0);
    }

    #[test]
    fn one_menu_for_each_legacy_and_modern_right_click() {
        let icon_id = 1 << 16;
        assert_eq!(notification_event(WM_RBUTTONUP as LPARAM), WM_CONTEXTMENU);
        assert_ne!(
            notification_event((icon_id | WM_RBUTTONUP) as LPARAM),
            WM_CONTEXTMENU
        );
        assert_eq!(
            notification_event((icon_id | WM_CONTEXTMENU) as LPARAM),
            WM_CONTEXTMENU
        );
    }

    #[test]
    fn popup_checks_and_routes_both_privacy_groups() {
        let menu = Menu::new(Privacy {
            ship: Visibility::Redact,
            location: Visibility::Hide,
        })
        .unwrap();
        for (position, action) in [
            (0, Action::Settings),
            (2, Action::Both(Visibility::Redact)),
            (3, Action::Both(Visibility::Hide)),
            (7, Action::Quit),
        ] {
            let id = unsafe { GetMenuItemID(menu.root, position) };
            assert_eq!(menu.actions[id as usize - 1], action);
        }
        for (position, selected, action) in [
            (
                4,
                Visibility::Redact,
                Action::Ship as fn(Visibility) -> Action,
            ),
            (5, Visibility::Hide, Action::Location),
        ] {
            let group = unsafe { GetSubMenu(menu.root, position) };
            assert!(!group.is_null());
            for (i, (_, choice)) in CHOICES.iter().enumerate() {
                let id = unsafe { GetMenuItemID(group, i as i32) };
                let state = unsafe { GetMenuState(group, id, MF_BYCOMMAND) };
                assert_eq!(state & MF_CHECKED != 0, selected == *choice);
                assert_eq!(menu.actions[id as usize - 1], action(*choice));
            }
        }
    }
}
