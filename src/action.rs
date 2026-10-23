//! The action vocabulary — the model-agnostic computer-use action set. These
//! are the *inputs* the SDK executes; the schemas a host shows a model are
//! derived from them (see `crate::driver::ComputerUse::tool_schema`).

use serde::Deserialize;

/// Which permission a given action needs before it may run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    Accessibility,
    ScreenRecording,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MouseButton {
    #[default]
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
pub struct Region {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// A single computer-use action. Deserialize from a model's tool-call
/// arguments via [`Action::parse`].
#[derive(Debug, Clone)]
pub enum Action {
    Screenshot { region: Option<Region>, window_id: Option<u32>, max_width: Option<u32> },
    Click { x: i32, y: i32, button: MouseButton, count: u32 },
    MouseMove { x: i32, y: i32 },
    Type { text: String },
    Key { key: String, action: KeyAction },
    Scroll { x: i32, y: i32, delta_x: i32, delta_y: i32 },
    Drag { x1: i32, y1: i32, x2: i32, y2: i32, steps: u32 },
    Wait { seconds: f64 },
    Zoom { region: Region, window_id: Option<u32> },
    ListWindows { limit: i64, offset: i64, include_hidden: bool },
    ScanElements { window_id: Option<u32>, limit: i64, offset: i64 },
    OcrScreen { window_id: Option<u32> },
    SetValue { value: String, x: Option<i32>, y: Option<i32>, window_id: Option<u32>, element_description: Option<String> },
    ListApps,
    ActivateApp { target: String },
    OpenApp { app: String },
    TerminateApp { target: String, force: bool },
    GetFocusedApp,
    WaitUntil { window_name: String, timeout_seconds: f64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeyAction {
    #[default]
    Press,
    Down,
    Up,
}

impl Action {
    /// Parse a tool name (without the `computer-use_` prefix) plus its JSON
    /// arguments into a typed action.
    pub fn parse(name: &str, args: &serde_json::Value) -> Result<Self, crate::Error> {
        let de = |e: serde_json::Error| crate::Error::InvalidArgs(format!("{name}: {e}"));
        Ok(match name {
            "screenshot" => {
                #[derive(Deserialize, Default)] struct A { region: Option<Region>, window_id: Option<u32>, max_width: Option<u32> }
                let a: A = serde_json::from_value(args.clone()).map_err(de)?;
                Action::Screenshot { region: a.region, window_id: a.window_id, max_width: a.max_width }
            }
            "click" | "double_click" => {
                #[derive(Deserialize, Default)] struct A { x: i32, y: i32, button: Option<MouseButton>, click_count: Option<u32> }
                let a: A = serde_json::from_value(args.clone()).map_err(de)?;
                let count = if name == "double_click" { 2 } else { a.click_count.unwrap_or(1) };
                Action::Click { x: a.x, y: a.y, button: a.button.unwrap_or_default(), count }
            }
            "mouse_move" => {
                #[derive(Deserialize)] struct A { x: i32, y: i32 }
                let a: A = serde_json::from_value(args.clone()).map_err(de)?;
                Action::MouseMove { x: a.x, y: a.y }
            }
            "type" => {
                #[derive(Deserialize)] struct A { text: String }
                let a: A = serde_json::from_value(args.clone()).map_err(de)?;
                Action::Type { text: a.text }
            }
            "key" => {
                #[derive(Deserialize)] struct A { key: String, action: Option<String> }
                let a: A = serde_json::from_value(args.clone()).map_err(de)?;
                let action = match a.action.as_deref() {
                    Some("down") => KeyAction::Down,
                    Some("up") => KeyAction::Up,
                    _ => KeyAction::Press,
                };
                Action::Key { key: a.key, action }
            }
            "scroll" => {
                #[derive(Deserialize)] struct A { x: i32, y: i32, delta_x: i32, delta_y: i32 }
                let a: A = serde_json::from_value(args.clone()).map_err(de)?;
                Action::Scroll { x: a.x, y: a.y, delta_x: a.delta_x, delta_y: a.delta_y }
            }
            "drag" => {
                #[derive(Deserialize)] struct A { x1: i32, y1: i32, x2: i32, y2: i32, steps: Option<u32> }
                let a: A = serde_json::from_value(args.clone()).map_err(de)?;
                Action::Drag { x1: a.x1, y1: a.y1, x2: a.x2, y2: a.y2, steps: a.steps.unwrap_or(10).min(100) }
            }
            "wait" => {
                #[derive(Deserialize)] struct A { seconds: f64 }
                let a: A = serde_json::from_value(args.clone()).map_err(de)?;
                Action::Wait { seconds: a.seconds }
            }
            "zoom" => {
                #[derive(Deserialize)] struct A { region: Region, window_id: Option<u32> }
                let a: A = serde_json::from_value(args.clone()).map_err(de)?;
                Action::Zoom { region: a.region, window_id: a.window_id }
            }
            "list_windows" => {
                #[derive(Deserialize, Default)] struct A { limit: Option<i64>, offset: Option<i64>, include_hidden: Option<bool> }
                let a: A = serde_json::from_value(args.clone()).map_err(de)?;
                Action::ListWindows { limit: a.limit.unwrap_or(50).clamp(1, 200), offset: a.offset.unwrap_or(0), include_hidden: a.include_hidden.unwrap_or(false) }
            }
            "scan_elements" => {
                #[derive(Deserialize, Default)] struct A { window_id: Option<u32>, limit: Option<i64>, offset: Option<i64> }
                let a: A = serde_json::from_value(args.clone()).map_err(de)?;
                Action::ScanElements { window_id: a.window_id, limit: a.limit.unwrap_or(50).clamp(1, 200), offset: a.offset.unwrap_or(0) }
            }
            "ocr_screen" => {
                #[derive(Deserialize, Default)] struct A { window_id: Option<u32> }
                let a: A = serde_json::from_value(args.clone()).map_err(de)?;
                Action::OcrScreen { window_id: a.window_id }
            }
            "set_value" => {
                #[derive(Deserialize)] struct A { value: String, x: Option<i32>, y: Option<i32>, window_id: Option<u32>, element_description: Option<String> }
                let a: A = serde_json::from_value(args.clone()).map_err(de)?;
                Action::SetValue { value: a.value, x: a.x, y: a.y, window_id: a.window_id, element_description: a.element_description }
            }
            "list_apps" => Action::ListApps,
            "activate_app" => {
                #[derive(Deserialize)] struct A { target: String }
                let a: A = serde_json::from_value(args.clone()).map_err(de)?;
                Action::ActivateApp { target: a.target }
            }
            "open_app" => {
                #[derive(Deserialize)] struct A { app: String }
                let a: A = serde_json::from_value(args.clone()).map_err(de)?;
                Action::OpenApp { app: a.app }
            }
            "terminate_app" => {
                #[derive(Deserialize)] struct A { target: String, force: Option<bool> }
                let a: A = serde_json::from_value(args.clone()).map_err(de)?;
                Action::TerminateApp { target: a.target, force: a.force.unwrap_or(false) }
            }
            "get_focused_app" => Action::GetFocusedApp,
            "wait_until" => {
                #[derive(Deserialize)] struct A { window_name: String, timeout_seconds: Option<f64> }
                let a: A = serde_json::from_value(args.clone()).map_err(de)?;
                Action::WaitUntil { window_name: a.window_name, timeout_seconds: a.timeout_seconds.unwrap_or(15.0).clamp(0.0, 60.0) }
            }
            other => return Err(crate::Error::InvalidArgs(format!("unknown action '{other}'"))),
        })
    }

    /// The capability the host must hold before this action may run.
    pub fn capability(&self) -> Capability {
        match self {
            Action::Screenshot { .. } | Action::ListWindows { .. } | Action::Zoom { .. } | Action::OcrScreen { .. } => Capability::ScreenRecording,
            _ => Capability::Accessibility,
        }
    }
}

/// Every action name (without prefix), for schema/catalog generation.
pub const ACTION_NAMES: &[&str] = &[
    "screenshot", "click", "double_click", "mouse_move", "type", "key",
    "scroll", "wait", "list_windows", "zoom", "set_value", "drag",
    "list_apps", "activate_app", "open_app", "terminate_app",
    "get_focused_app", "scan_elements", "ocr_screen", "wait_until",
];
