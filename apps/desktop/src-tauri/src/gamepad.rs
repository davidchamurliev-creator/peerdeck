use std::sync::{Mutex, OnceLock};
#[cfg(any(target_os = "windows", test))]
use std::time::{Duration, Instant};

use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GamepadStatusPayload {
    pub connected: bool,
    pub name: Option<String>,
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[derive(Debug, Clone, Serialize)]
pub struct GamepadActionPayload {
    pub action: String,
}

static GAMEPAD_STATUS: OnceLock<Mutex<GamepadStatusPayload>> = OnceLock::new();

fn status_cell() -> &'static Mutex<GamepadStatusPayload> {
    GAMEPAD_STATUS.get_or_init(|| {
        Mutex::new(GamepadStatusPayload {
            connected: false,
            name: None,
        })
    })
}

#[tauri::command]
pub fn get_gamepad_status() -> GamepadStatusPayload {
    status_cell()
        .lock()
        .map(|g| g.clone())
        .unwrap_or(GamepadStatusPayload {
            connected: false,
            name: None,
        })
}

#[cfg(not(target_os = "windows"))]
pub fn spawn_gamepad_poller(_app: tauri::AppHandle) {}

#[cfg(any(target_os = "windows", test))]
const JOY_RETURNALL: u32 = 0xFF;

#[cfg(any(target_os = "windows", test))]
const SONY_VID: u16 = 0x054C;

#[cfg(any(target_os = "windows", test))]
const DIR_REPEAT_INTERVAL: Duration = Duration::from_millis(210);

#[cfg(any(target_os = "windows", test))]
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct XInputGamepad {
    w_buttons: u16,
    b_left_trigger: u8,
    b_right_trigger: u8,
    s_thumb_lx: i16,
    s_thumb_ly: i16,
    s_thumb_rx: i16,
    s_thumb_ry: i16,
}

#[cfg(any(target_os = "windows", test))]
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct XInputState {
    dw_packet_number: u32,
    gamepad: XInputGamepad,
}

#[cfg(any(target_os = "windows", test))]
#[allow(dead_code)]
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
struct JoyInfoEx {
    dw_size: u32,
    dw_flags: u32,
    dw_x: u32,
    dw_y: u32,
    dw_z: u32,
    dw_r: u32,
    dw_u: u32,
    dw_v: u32,
    dw_buttons: u32,
    dw_button_number: u32,
    dw_pov: u32,
    dw_reserved1: u32,
    dw_reserved2: u32,
}

#[cfg(any(target_os = "windows", test))]
#[allow(dead_code)]
#[repr(C)]
#[derive(Clone, Copy)]
struct JoyCapsW {
    w_mid: u16,
    w_pid: u16,
    sz_pname: [u16; 32],
    w_xmin: u32,
    w_xmax: u32,
    w_ymin: u32,
    w_ymax: u32,
    w_zmin: u32,
    w_zmax: u32,
    w_num_buttons: u32,
    w_period_min: u32,
    w_period_max: u32,
    w_rmin: u32,
    w_rmax: u32,
    w_umin: u32,
    w_umax: u32,
    w_vmin: u32,
    w_vmax: u32,
    w_caps: u32,
    w_max_axes: u32,
    w_num_axes: u32,
    w_max_buttons: u32,
    sz_reg_key: [u16; 32],
    sz_oem_vxd: [u16; 260],
}

#[cfg(any(target_os = "windows", test))]
impl Default for JoyCapsW {
    fn default() -> Self {
        Self {
            w_mid: 0,
            w_pid: 0,
            sz_pname: [0; 32],
            w_xmin: 0,
            w_xmax: 0,
            w_ymin: 0,
            w_ymax: 0,
            w_zmin: 0,
            w_zmax: 0,
            w_num_buttons: 0,
            w_period_min: 0,
            w_period_max: 0,
            w_rmin: 0,
            w_rmax: 0,
            w_umin: 0,
            w_umax: 0,
            w_vmin: 0,
            w_vmax: 0,
            w_caps: 0,
            w_max_axes: 0,
            w_num_axes: 0,
            w_max_buttons: 0,
            sz_reg_key: [0; 32],
            sz_oem_vxd: [0; 260],
        }
    }
}

#[cfg(any(target_os = "windows", test))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct GamepadButtons {
    left: bool,
    right: bool,
    up: bool,
    down: bool,
    confirm: bool,
    back: bool,
    prev_tab: bool,
    next_tab: bool,
}

#[cfg(any(target_os = "windows", test))]
fn effective_deadzone(deadzone: f32) -> f32 {
    crate::state::sanitize_gamepad_deadzone(deadzone)
        .unwrap_or(crate::state::DEFAULT_GAMEPAD_DEADZONE)
}

#[cfg(any(target_os = "windows", test))]
fn apply_confirm_cancel_swap(
    confirm: bool,
    back: bool,
    swap_confirm_cancel: bool,
) -> (bool, bool) {
    if swap_confirm_cancel {
        (back, confirm)
    } else {
        (confirm, back)
    }
}

#[cfg(any(target_os = "windows", test))]
fn decode_xinput_gamepad(
    pad: &XInputGamepad,
    deadzone: f32,
    swap_confirm_cancel: bool,
) -> GamepadButtons {
    let dz = f64::from(effective_deadzone(deadzone));
    let lx = f64::from(pad.s_thumb_lx) / 32767.0;
    let ly = f64::from(pad.s_thumb_ly) / 32767.0;
    let (confirm, back) = apply_confirm_cancel_swap(
        (pad.w_buttons & 0x1000) != 0,
        (pad.w_buttons & 0x2000) != 0,
        swap_confirm_cancel,
    );
    GamepadButtons {
        up: (pad.w_buttons & 0x0001) != 0 || ly > dz,
        down: (pad.w_buttons & 0x0002) != 0 || ly < -dz,
        left: (pad.w_buttons & 0x0004) != 0 || lx < -dz,
        right: (pad.w_buttons & 0x0008) != 0 || lx > dz,
        confirm,
        back,
        prev_tab: (pad.w_buttons & 0x0100) != 0,
        next_tab: (pad.w_buttons & 0x0200) != 0,
    }
}

#[cfg(any(target_os = "windows", test))]
fn decode_pov(dw_pov: u32) -> (bool, bool, bool, bool) {
    if dw_pov == 65535 || dw_pov > 35999 {
        return (false, false, false, false);
    }
    let up = dw_pov >= 31500 || dw_pov <= 4500;
    let right = (4500..=13500).contains(&dw_pov);
    let down = (13500..=22500).contains(&dw_pov);
    let left = (22500..=31500).contains(&dw_pov);
    (up, right, down, left)
}

#[cfg(any(target_os = "windows", test))]
fn decode_axis_deadzone(value: u32, min: u32, max: u32, deadzone: f32) -> (bool, bool) {
    if max <= min {
        return (false, false);
    }
    let dz = f64::from(effective_deadzone(deadzone));
    let min_f = f64::from(min);
    let max_f = f64::from(max);
    let mid = (min_f + max_f) * 0.5;
    let half = (max_f - min_f) * 0.5;
    let norm = (f64::from(value) - mid) / half;
    (norm < -dz, norm > dz)
}

#[cfg(any(target_os = "windows", test))]
fn decode_winmm_buttons(
    info: &JoyInfoEx,
    caps: &JoyCapsW,
    deadzone: f32,
    swap_confirm_cancel: bool,
) -> GamepadButtons {
    let (pov_up, pov_right, pov_down, pov_left) = decode_pov(info.dw_pov);
    let (stick_left, stick_right) =
        decode_axis_deadzone(info.dw_x, caps.w_xmin, caps.w_xmax, deadzone);
    let (stick_up, stick_down) =
        decode_axis_deadzone(info.dw_y, caps.w_ymin, caps.w_ymax, deadzone);

    let (raw_confirm, raw_back) = if caps.w_mid == SONY_VID {
        (
            (info.dw_buttons & (1 << 1)) != 0,
            (info.dw_buttons & (1 << 2)) != 0,
        )
    } else {
        (
            (info.dw_buttons & (1 << 0)) != 0,
            (info.dw_buttons & (1 << 1)) != 0,
        )
    };
    let (confirm, back) = apply_confirm_cancel_swap(raw_confirm, raw_back, swap_confirm_cancel);

    GamepadButtons {
        left: pov_left || stick_left,
        right: pov_right || stick_right,
        up: pov_up || stick_up,
        down: pov_down || stick_down,
        confirm,
        back,
        prev_tab: (info.dw_buttons & (1 << 4)) != 0,
        next_tab: (info.dw_buttons & (1 << 5)) != 0,
    }
}

#[cfg(any(target_os = "windows", test))]
fn resolve_winmm_name(caps: &JoyCapsW) -> String {
    if caps.w_mid == SONY_VID {
        if caps.w_pid == 0x0CE6 || caps.w_pid == 0x0DF2 {
            return "DualSense Wireless Controller".to_string();
        }
        if caps.w_pid == 0x05C4 || caps.w_pid == 0x09CC {
            return "DualShock 4 Controller".to_string();
        }
    }
    let end = caps
        .sz_pname
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(caps.sz_pname.len());
    let decoded = String::from_utf16_lossy(&caps.sz_pname[..end])
        .trim()
        .to_string();
    if decoded.is_empty() {
        "Gamepad Controller".to_string()
    } else {
        decoded
    }
}

#[cfg(any(target_os = "windows", test))]
#[derive(Debug, Default)]
struct GamepadInputTracker {
    prev: GamepadButtons,
    dir_last_fired: [Option<Instant>; 4],
}

#[cfg(any(target_os = "windows", test))]
impl GamepadInputTracker {
    fn step(&mut self, curr: GamepadButtons, now: Instant) -> Vec<&'static str> {
        let mut actions = Vec::new();
        let dirs = [
            (0usize, curr.left, self.prev.left, "left"),
            (1usize, curr.right, self.prev.right, "right"),
            (2usize, curr.up, self.prev.up, "up"),
            (3usize, curr.down, self.prev.down, "down"),
        ];

        for (idx, active, was_active, name) in dirs {
            if active {
                let should_fire = if !was_active {
                    true
                } else {
                    self.dir_last_fired[idx]
                        .is_none_or(|last| now.duration_since(last) >= DIR_REPEAT_INTERVAL)
                };
                if should_fire {
                    actions.push(name);
                    self.dir_last_fired[idx] = Some(now);
                }
            } else {
                self.dir_last_fired[idx] = None;
            }
        }

        if curr.confirm && !self.prev.confirm {
            actions.push("confirm");
        }
        if curr.back && !self.prev.back {
            actions.push("back");
        }
        if curr.prev_tab && !self.prev.prev_tab {
            actions.push("prev_tab");
        }
        if curr.next_tab && !self.prev.next_tab {
            actions.push("next_tab");
        }

        self.prev = curr;
        actions
    }

    fn sync_unfocused(&mut self, curr: GamepadButtons, now: Instant) {
        self.prev = curr;
        let held = [curr.left, curr.right, curr.up, curr.down];
        for (idx, active) in held.into_iter().enumerate() {
            self.dir_last_fired[idx] = if active { Some(now) } else { None };
        }
    }

    fn reset(&mut self) {
        self.prev = GamepadButtons::default();
        self.dir_last_fired = [None; 4];
    }
}

#[cfg(target_os = "windows")]
mod win_backend {
    use std::ffi::{CStr, c_char, c_void};
    use std::mem::{size_of, transmute};
    use std::sync::atomic::Ordering;
    use std::time::{Duration, Instant};

    use tauri::Manager;

    use super::{
        GamepadActionPayload, GamepadButtons, GamepadInputTracker, GamepadStatusPayload,
        JOY_RETURNALL, JoyCapsW, JoyInfoEx, XInputState, decode_winmm_buttons,
        decode_xinput_gamepad, resolve_winmm_name, status_cell,
    };
    use crate::state::{AppState, emit_if_window_exists};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryA(lp_lib_file_name: *const c_char) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const c_char) -> *const c_void;
        fn FreeLibrary(h_lib_module: *mut c_void) -> i32;
    }

    type XInputGetStateFn = unsafe extern "system" fn(u32, *mut XInputState) -> u32;
    type JoyGetNumDevsFn = unsafe extern "system" fn() -> u32;
    type JoyGetPosExFn = unsafe extern "system" fn(u32, *mut JoyInfoEx) -> u32;
    type JoyGetDevCapsWFn = unsafe extern "system" fn(usize, *mut JoyCapsW, u32) -> u32;

    struct XInputLib {
        handle: *mut c_void,
        get_state: XInputGetStateFn,
    }

    impl XInputLib {
        fn load() -> Option<Self> {
            let candidates: [&CStr; 3] = [
                c"xinput1_4.dll",
                c"xinput1_3.dll",
                c"xinput9_1_0.dll",
            ];
            for dll in candidates {
                let handle = unsafe { LoadLibraryA(dll.as_ptr()) };
                if handle.is_null() {
                    continue;
                }
                let proc_ptr = unsafe { GetProcAddress(handle, c"XInputGetState".as_ptr()) };
                if proc_ptr.is_null() {
                    unsafe {
                        FreeLibrary(handle);
                    }
                    continue;
                }
                let get_state =
                    unsafe { transmute::<*const c_void, XInputGetStateFn>(proc_ptr) };
                return Some(Self { handle, get_state });
            }
            None
        }

        fn poll(&self, deadzone: f32, swap_confirm_cancel: bool) -> Option<(String, GamepadButtons)> {
            for slot in 0..4u32 {
                let mut state = XInputState::default();
                let res = unsafe { (self.get_state)(slot, &mut state) };
                if res == 0 {
                    let name = format!("Xbox Controller {}", slot + 1);
                    let buttons =
                        decode_xinput_gamepad(&state.gamepad, deadzone, swap_confirm_cancel);
                    return Some((name, buttons));
                }
            }
            None
        }
    }

    impl Drop for XInputLib {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                unsafe {
                    FreeLibrary(self.handle);
                }
            }
        }
    }

    struct WinMmLib {
        handle: *mut c_void,
        joy_get_num_devs: JoyGetNumDevsFn,
        joy_get_pos_ex: JoyGetPosExFn,
        joy_get_dev_caps_w: JoyGetDevCapsWFn,
    }

    impl WinMmLib {
        fn load() -> Option<Self> {
            let handle = unsafe { LoadLibraryA(c"winmm.dll".as_ptr()) };
            if handle.is_null() {
                return None;
            }
            let p_num = unsafe { GetProcAddress(handle, c"joyGetNumDevs".as_ptr()) };
            let p_pos = unsafe { GetProcAddress(handle, c"joyGetPosEx".as_ptr()) };
            let p_caps = unsafe { GetProcAddress(handle, c"joyGetDevCapsW".as_ptr()) };
            if p_num.is_null() || p_pos.is_null() || p_caps.is_null() {
                unsafe {
                    FreeLibrary(handle);
                }
                return None;
            }
            let joy_get_num_devs =
                unsafe { transmute::<*const c_void, JoyGetNumDevsFn>(p_num) };
            let joy_get_pos_ex = unsafe { transmute::<*const c_void, JoyGetPosExFn>(p_pos) };
            let joy_get_dev_caps_w =
                unsafe { transmute::<*const c_void, JoyGetDevCapsWFn>(p_caps) };
            Some(Self {
                handle,
                joy_get_num_devs,
                joy_get_pos_ex,
                joy_get_dev_caps_w,
            })
        }

        fn poll(&self, deadzone: f32, swap_confirm_cancel: bool) -> Option<(String, GamepadButtons)> {
            let max_devs = unsafe { (self.joy_get_num_devs)() }.min(16);
            for id in 0..max_devs {
                let mut caps = JoyCapsW::default();
                let caps_res = unsafe {
                    (self.joy_get_dev_caps_w)(id as usize, &mut caps, size_of::<JoyCapsW>() as u32)
                };
                if caps_res != 0 || caps.w_num_buttons < 4 {
                    continue;
                }
                let mut info = JoyInfoEx {
                    dw_size: size_of::<JoyInfoEx>() as u32,
                    dw_flags: JOY_RETURNALL,
                    ..Default::default()
                };
                let pos_res = unsafe { (self.joy_get_pos_ex)(id, &mut info) };
                if pos_res == 0 {
                    let name = resolve_winmm_name(&caps);
                    let buttons =
                        decode_winmm_buttons(&info, &caps, deadzone, swap_confirm_cancel);
                    return Some((name, buttons));
                }
            }
            None
        }
    }

    impl Drop for WinMmLib {
        fn drop(&mut self) {
            if !self.handle.is_null() {
                unsafe {
                    FreeLibrary(self.handle);
                }
            }
        }
    }

    pub fn spawn(app: tauri::AppHandle) {
        let _ = std::thread::Builder::new()
            .name("peerdeck-gamepad".into())
            .spawn(move || {
                let xinput = XInputLib::load();
                let winmm = WinMmLib::load();
                if xinput.is_none() && winmm.is_none() {
                    return;
                }

                let mut last_status = GamepadStatusPayload {
                    connected: false,
                    name: None,
                };
                let mut tracker = GamepadInputTracker::default();
                let state = app.state::<AppState>();

                loop {
                    let deadzone =
                        state.gamepad_deadzone_milli.load(Ordering::Relaxed) as f32 / 1000.0;
                    let swap_confirm_cancel =
                        state.gamepad_swap_confirm_cancel.load(Ordering::Relaxed);
                    let polled = xinput
                        .as_ref()
                        .and_then(|lib| lib.poll(deadzone, swap_confirm_cancel))
                        .or_else(|| {
                            winmm
                                .as_ref()
                                .and_then(|lib| lib.poll(deadzone, swap_confirm_cancel))
                        });

                    let next_status = match &polled {
                        Some((name, _)) => GamepadStatusPayload {
                            connected: true,
                            name: Some(name.clone()),
                        },
                        None => GamepadStatusPayload {
                            connected: false,
                            name: None,
                        },
                    };

                    if next_status != last_status {
                        if let Ok(mut guard) = status_cell().lock() {
                            *guard = next_status.clone();
                        }
                        emit_if_window_exists(&app, "gamepad-status", next_status.clone());
                        last_status = next_status;
                    }

                    let focused = app
                        .get_webview_window("main")
                        .and_then(|w| w.is_focused().ok())
                        .unwrap_or(false);

                    if let Some((_, buttons)) = polled {
                        let now = Instant::now();
                        if focused {
                            for action in tracker.step(buttons, now) {
                                emit_if_window_exists(
                                    &app,
                                    "gamepad-event",
                                    GamepadActionPayload {
                                        action: action.to_string(),
                                    },
                                );
                            }
                        } else {
                            tracker.sync_unfocused(buttons, now);
                        }
                        std::thread::sleep(Duration::from_millis(16));
                    } else {
                        tracker.reset();
                        std::thread::sleep(Duration::from_millis(500));
                    }
                }
            });
    }
}

#[cfg(target_os = "windows")]
pub fn spawn_gamepad_poller(app: tauri::AppHandle) {
    win_backend::spawn(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffi_struct_sizes_match_windows_abi() {
        assert_eq!(std::mem::size_of::<XInputGamepad>(), 12);
        assert_eq!(std::mem::size_of::<XInputState>(), 16);
        assert_eq!(std::mem::size_of::<JoyInfoEx>(), 52);
        assert_eq!(std::mem::size_of::<JoyCapsW>(), 728);
    }

    #[test]
    fn pov_hat_switch_decoding() {
        assert_eq!(decode_pov(65535), (false, false, false, false));
        assert_eq!(decode_pov(40000), (false, false, false, false));
        assert_eq!(decode_pov(0), (true, false, false, false));
        assert_eq!(decode_pov(4500), (true, true, false, false));
        assert_eq!(decode_pov(9000), (false, true, false, false));
        assert_eq!(decode_pov(13500), (false, true, true, false));
        assert_eq!(decode_pov(18000), (false, false, true, false));
        assert_eq!(decode_pov(22500), (false, false, true, true));
        assert_eq!(decode_pov(27000), (false, false, false, true));
        assert_eq!(decode_pov(31500), (true, false, false, true));
        assert_eq!(decode_pov(35999), (true, false, false, false));
    }

    #[test]
    fn stick_deadzone_math() {
        assert_eq!(decode_axis_deadzone(32767, 0, 65535, 0.45), (false, false));
        assert_eq!(decode_axis_deadzone(20000, 0, 65535, 0.45), (false, false));
        assert_eq!(decode_axis_deadzone(45000, 0, 65535, 0.45), (false, false));
        assert_eq!(decode_axis_deadzone(10000, 0, 65535, 0.45), (true, false));
        assert_eq!(decode_axis_deadzone(55000, 0, 65535, 0.45), (false, true));
        assert_eq!(decode_axis_deadzone(0, 0, 0, 0.24), (false, false));
        assert_eq!(decode_axis_deadzone(100, 500, 100, 0.24), (false, false));

        assert_eq!(decode_axis_deadzone(26000, 0, 65535, 0.24), (false, false));
        assert_eq!(decode_axis_deadzone(20000, 0, 65535, 0.24), (true, false));
        assert_eq!(decode_axis_deadzone(28000, 0, 65535, 0.10), (true, false));
        assert_eq!(decode_axis_deadzone(30500, 0, 65535, 0.01), (false, false));
        assert_eq!(decode_axis_deadzone(15000, 0, 65535, 0.99), (true, false));
        assert_eq!(decode_axis_deadzone(20000, 0, 65535, f32::NAN), (true, false));
        assert_eq!(decode_axis_deadzone(26000, 0, 65535, f32::INFINITY), (false, false));
    }

    #[test]
    fn sony_vid_vs_generic_button_mapping_and_names() {
        let mut sony_caps = JoyCapsW {
            w_mid: SONY_VID,
            w_pid: 0x0CE6,
            w_xmin: 0,
            w_xmax: 65535,
            w_ymin: 0,
            w_ymax: 65535,
            w_num_buttons: 14,
            ..Default::default()
        };
        assert_eq!(resolve_winmm_name(&sony_caps), "DualSense Wireless Controller");

        sony_caps.w_pid = 0x09CC;
        assert_eq!(resolve_winmm_name(&sony_caps), "DualShock 4 Controller");

        let info_bit1 = JoyInfoEx {
            dw_size: std::mem::size_of::<JoyInfoEx>() as u32,
            dw_flags: JOY_RETURNALL,
            dw_x: 32767,
            dw_y: 32767,
            dw_pov: 65535,
            dw_buttons: 1 << 1,
            ..Default::default()
        };
        let sony_btn = decode_winmm_buttons(&info_bit1, &sony_caps, 0.24, false);
        assert!(sony_btn.confirm);
        assert!(!sony_btn.back);

        let sony_btn_swapped = decode_winmm_buttons(&info_bit1, &sony_caps, 0.24, true);
        assert!(!sony_btn_swapped.confirm);
        assert!(sony_btn_swapped.back);

        let info_bit2 = JoyInfoEx {
            dw_buttons: (1 << 2) | (1 << 4) | (1 << 5),
            ..info_bit1
        };
        let sony_btn2 = decode_winmm_buttons(&info_bit2, &sony_caps, 0.24, false);
        assert!(!sony_btn2.confirm);
        assert!(sony_btn2.back);
        assert!(sony_btn2.prev_tab);
        assert!(sony_btn2.next_tab);

        let sony_btn2_swapped = decode_winmm_buttons(&info_bit2, &sony_caps, 0.24, true);
        assert!(sony_btn2_swapped.confirm);
        assert!(!sony_btn2_swapped.back);
        assert!(sony_btn2_swapped.prev_tab);
        assert!(sony_btn2_swapped.next_tab);

        let mut generic_caps = JoyCapsW {
            w_mid: 0x045E,
            w_pid: 0x028E,
            w_xmin: 0,
            w_xmax: 65535,
            w_ymin: 0,
            w_ymax: 65535,
            w_num_buttons: 10,
            ..Default::default()
        };
        for (idx, unit) in "Pro Pad".encode_utf16().enumerate() {
            generic_caps.sz_pname[idx] = unit;
        }
        assert_eq!(resolve_winmm_name(&generic_caps), "Pro Pad");

        let gen_btn_bit1 = decode_winmm_buttons(&info_bit1, &generic_caps, 0.24, false);
        assert!(!gen_btn_bit1.confirm);
        assert!(gen_btn_bit1.back);

        let gen_btn_bit1_swapped = decode_winmm_buttons(&info_bit1, &generic_caps, 0.24, true);
        assert!(gen_btn_bit1_swapped.confirm);
        assert!(!gen_btn_bit1_swapped.back);

        let info_bit0 = JoyInfoEx {
            dw_buttons: 1 << 0,
            ..info_bit1
        };
        let gen_btn_bit0 = decode_winmm_buttons(&info_bit0, &generic_caps, 0.24, false);
        assert!(gen_btn_bit0.confirm);
        assert!(!gen_btn_bit0.back);

        let gen_btn_bit0_swapped = decode_winmm_buttons(&info_bit0, &generic_caps, 0.24, true);
        assert!(!gen_btn_bit0_swapped.confirm);
        assert!(gen_btn_bit0_swapped.back);
    }

    #[test]
    fn xinput_decoding_buttons_and_thumbstick() {
        let pad = XInputGamepad {
            w_buttons: 0x1000 | 0x0200,
            s_thumb_lx: -20000,
            s_thumb_ly: 20000,
            ..Default::default()
        };
        let decoded = decode_xinput_gamepad(&pad, 0.24, false);
        assert!(decoded.confirm);
        assert!(!decoded.back);
        assert!(decoded.next_tab);
        assert!(!decoded.prev_tab);
        assert!(decoded.left);
        assert!(!decoded.right);
        assert!(decoded.up);
        assert!(!decoded.down);

        let swapped = decode_xinput_gamepad(&pad, 0.24, true);
        assert!(!swapped.confirm);
        assert!(swapped.back);
        assert!(swapped.next_tab);

        let pad_b_only = XInputGamepad {
            w_buttons: 0x2000,
            ..Default::default()
        };
        let b_normal = decode_xinput_gamepad(&pad_b_only, 0.24, false);
        assert!(!b_normal.confirm);
        assert!(b_normal.back);
        let b_swapped = decode_xinput_gamepad(&pad_b_only, 0.24, true);
        assert!(b_swapped.confirm);
        assert!(!b_swapped.back);

        let mid_tilt = XInputGamepad {
            s_thumb_lx: 10000,
            s_thumb_ly: -10000,
            ..Default::default()
        };
        let tight = decode_xinput_gamepad(&mid_tilt, 0.20, false);
        assert!(tight.right);
        assert!(tight.down);
        let wide = decode_xinput_gamepad(&mid_tilt, 0.40, false);
        assert!(!wide.right);
        assert!(!wide.down);

        let tiny_tilt = XInputGamepad {
            s_thumb_lx: 2000,
            ..Default::default()
        };
        let clamped_low = decode_xinput_gamepad(&tiny_tilt, 0.01, false);
        assert!(!clamped_low.right);

        let large_tilt = XInputGamepad {
            s_thumb_lx: 20000,
            ..Default::default()
        };
        let clamped_high = decode_xinput_gamepad(&large_tilt, 0.99, false);
        assert!(clamped_high.right);
    }

    #[test]
    fn live_atomics_drive_deadzone_and_swap_immediately() {
        use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

        let deadzone_milli = AtomicU32::new(crate::state::gamepad_deadzone_to_milli(0.24));
        let swap_flag = AtomicBool::new(false);
        let pad = XInputGamepad {
            w_buttons: 0x1000,
            s_thumb_lx: 10000,
            ..Default::default()
        };

        let dz1 = deadzone_milli.load(Ordering::Relaxed) as f32 / 1000.0;
        let b1 = decode_xinput_gamepad(&pad, dz1, swap_flag.load(Ordering::Relaxed));
        assert!(b1.right);
        assert!(b1.confirm);
        assert!(!b1.back);

        deadzone_milli.store(
            crate::state::gamepad_deadzone_to_milli(0.45),
            Ordering::Relaxed,
        );
        swap_flag.store(true, Ordering::Relaxed);

        let dz2 = deadzone_milli.load(Ordering::Relaxed) as f32 / 1000.0;
        let b2 = decode_xinput_gamepad(&pad, dz2, swap_flag.load(Ordering::Relaxed));
        assert!(!b2.right);
        assert!(!b2.confirm);
        assert!(b2.back);
    }

    #[test]
    fn tracker_edge_detect_repeat_and_focus_gate() {
        let mut tracker = GamepadInputTracker::default();
        let t0 = Instant::now();

        let press = GamepadButtons {
            left: true,
            confirm: true,
            ..Default::default()
        };
        assert_eq!(tracker.step(press, t0), vec!["left", "confirm"]);

        let t1 = t0 + Duration::from_millis(100);
        assert!(tracker.step(press, t1).is_empty());

        let t2 = t0 + Duration::from_millis(215);
        assert_eq!(tracker.step(press, t2), vec!["left"]);

        let t3 = t2 + Duration::from_millis(50);
        let held_while_unfocused = GamepadButtons {
            right: true,
            back: true,
            ..Default::default()
        };
        tracker.sync_unfocused(held_while_unfocused, t3);

        let t4 = t3 + Duration::from_millis(16);
        assert!(tracker.step(held_while_unfocused, t4).is_empty());

        let t5 = t3 + Duration::from_millis(220);
        assert_eq!(tracker.step(held_while_unfocused, t5), vec!["right"]);

        tracker.reset();
        let t6 = t5 + Duration::from_millis(16);
        assert_eq!(tracker.step(held_while_unfocused, t6), vec!["right", "back"]);
    }
}
