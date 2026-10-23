//! The model-facing tool schema. Descriptions are intentionally terse — the
//! verbose per-tool prose the in-app driver embedded was a measurable
//! per-request token cost (thousands of tokens across 20 tools, on every
//! request, whether or not the tools were used). Recovery guidance lives once
//! in the crate docs, not in every schema.

use serde_json::{json, Value};

use crate::action::ACTION_NAMES;
use crate::TOOL_PREFIX;

fn obj(props: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": props, "required": required })
}

fn point() -> Value {
    json!({ "x": { "type": "integer" }, "y": { "type": "integer" } })
}

fn region() -> Value {
    json!({
        "type": "object",
        "properties": point(),
        "description": "x, y, width, height"
    })
}

/// The full tool schema for all actions: an array of
/// `{id, name, description, parameters}` where `id = "computer-use_<name>"`.
pub fn tool_schema() -> Value {
    let mut tools = Vec::new();
    let mut push = |name: &str, desc: &str, params: Value| {
        tools.push(json!({
            "id": format!("{TOOL_PREFIX}_{name}"),
            "name": format!("{TOOL_PREFIX}_{name}"),
            "description": desc,
            "parameters": params,
        }));
    };

    push("screenshot", "Capture the screen (or a region/window). Returns a downscaled image part plus its scale; divide coordinates by scale before acting.", obj(json!({
        "region": region(), "window_id": { "type": "integer" }, "max_width": { "type": "integer" }
    }), &[]));
    push("click", "Click at display coordinates.", obj(json!({
        "x": { "type": "integer" }, "y": { "type": "integer" },
        "button": { "type": "string", "enum": ["left", "right", "middle"] },
        "click_count": { "type": "integer" }
    }), &["x", "y"]));
    push("double_click", "Double-click at display coordinates.", obj(point(), &["x", "y"]));
    push("mouse_move", "Move the pointer.", obj(point(), &["x", "y"]));
    push("type", "Type text at the focus.", obj(json!({ "text": { "type": "string" } }), &["text"]));
    push("key", "Press a key or chord (e.g. \"Return\", \"cmd+a\"). action: press|down|up.", obj(json!({
        "key": { "type": "string" }, "action": { "type": "string", "enum": ["press", "down", "up"] }
    }), &["key"]));
    push("scroll", "Scroll at a point. delta_y positive = down.", obj(json!({
        "x": { "type": "integer" }, "y": { "type": "integer" },
        "delta_x": { "type": "integer" }, "delta_y": { "type": "integer" }
    }), &["x", "y", "delta_x", "delta_y"]));
    push("wait", "Wait N seconds.", obj(json!({ "seconds": { "type": "number" } }), &["seconds"]));
    push("list_windows", "List on-screen windows (front-to-back).", obj(json!({
        "limit": { "type": "integer" }, "offset": { "type": "integer" }, "include_hidden": { "type": "boolean" }
    }), &[]));
    push("zoom", "Crop+scale a region of the last screenshot for a closer look.", obj(json!({
        "region": region(), "window_id": { "type": "integer" }
    }), &["region"]));
    push("set_value", "Set a text field's value (by coordinates, or window_id + element_description).", obj(json!({
        "value": { "type": "string" }, "x": { "type": "integer" }, "y": { "type": "integer" },
        "window_id": { "type": "integer" }, "element_description": { "type": "string" }
    }), &["value"]));
    push("drag", "Drag from (x1,y1) to (x2,y2).", obj(json!({
        "x1": { "type": "integer" }, "y1": { "type": "integer" },
        "x2": { "type": "integer" }, "y2": { "type": "integer" }, "steps": { "type": "integer" }
    }), &["x1", "y1", "x2", "y2"]));
    push("list_apps", "List running applications.", obj(json!({}), &[]));
    push("activate_app", "Bring an app to the front (pid / bundle id / name).", obj(json!({ "target": { "type": "string" } }), &["target"]));
    push("open_app", "Open an app (name, path, or bundle id).", obj(json!({ "app": { "type": "string" } }), &["app"]));
    push("terminate_app", "Quit an app (pid / bundle id / name). force=true to force-quit.", obj(json!({
        "target": { "type": "string" }, "force": { "type": "boolean" }
    }), &["target"]));
    push("get_focused_app", "Get the frontmost application.", obj(json!({}), &[]));
    push("scan_elements", "List UI elements (indexed Set-of-Mark grounding) for the frontmost app or a window.", obj(json!({
        "window_id": { "type": "integer" }, "limit": { "type": "integer" }, "offset": { "type": "integer" }
    }), &[]));
    push("ocr_screen", "OCR the last screenshot into text.", obj(json!({ "window_id": { "type": "integer" } }), &[]));
    push("wait_until", "Wait until a window whose name contains window_name appears (never fails on timeout).", obj(json!({
        "window_name": { "type": "string" }, "timeout_seconds": { "type": "number" }
    }), &["window_name"]));

    debug_assert_eq!(tools.len(), ACTION_NAMES.len());
    Value::Array(tools)
}
