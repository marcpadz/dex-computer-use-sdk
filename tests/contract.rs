//! Contract tests for the parts of the SDK that don't need a screen:
//! action parsing, the tool schema shape, and the vision-aware result
//! contract. The byte-cap encode loop is exercised on macOS only (it needs
//! ImageIO), so it's gated.

use dex_computer_use::action::{Action, ACTION_NAMES};
use dex_computer_use::{ComputerUse, ComputerUseConfig, LifecycleState};

#[test]
fn parses_all_action_names() {
    for name in ACTION_NAMES {
        // A minimal-but-valid argument set per action.
        let args = match *name {
            "click" | "double_click" | "mouse_move" => serde_json::json!({"x":1,"y":2}),
            "type" => serde_json::json!({"text":"hi"}),
            "key" => serde_json::json!({"key":"Return"}),
            "scroll" => serde_json::json!({"x":0,"y":0,"delta_x":0,"delta_y":-3}),
            "drag" => serde_json::json!({"x1":0,"y1":0,"x2":10,"y2":10}),
            "wait" => serde_json::json!({"seconds":0.1}),
            "zoom" => serde_json::json!({"region":{"x":0,"y":0,"width":10,"height":10}}),
            "set_value" => serde_json::json!({"value":"v"}),
            "activate_app" | "terminate_app" => serde_json::json!({"target":"Safari"}),
            "open_app" => serde_json::json!({"app":"Safari"}),
            "wait_until" => serde_json::json!({"window_name":"X"}),
            _ => serde_json::json!({}),
        };
        assert!(
            Action::parse(name, &args).is_ok(),
            "action '{name}' failed to parse a valid arg set"
        );
    }
}

#[test]
fn unknown_action_is_an_invalid_args_error() {
    let err = Action::parse("teleport", &serde_json::json!({})).unwrap_err();
    assert!(matches!(err, dex_computer_use::Error::InvalidArgs(_)));
}

#[test]
fn tool_schema_covers_every_action_with_prefixed_ids() {
    let cu = ComputerUse::builder().config(ComputerUseConfig::default()).build();
    let schema = cu.tool_schema();
    let arr = schema.as_array().expect("schema is an array");
    assert_eq!(arr.len(), ACTION_NAMES.len());
    for t in arr {
        let id = t["id"].as_str().unwrap();
        assert!(id.starts_with("computer-use_"), "id not prefixed: {id}");
        let name = t["name"].as_str().unwrap();
        assert_eq!(id, name, "id and name match");
        assert!(t["description"].as_str().unwrap().len() < 160, "description stays terse");
    }
}

#[tokio::test]
async fn lifecycle_requires_start_before_actions() {
    let cu = ComputerUse::builder().config(ComputerUseConfig::default()).build();
    assert_eq!(cu.health().state, LifecycleState::Idle);
    // Any action before start() is NotRunning — independent of permissions.
    let err = cu.execute(Action::Wait { seconds: 0.0 }).await.unwrap_err();
    assert!(matches!(err, dex_computer_use::Error::NotRunning));
    cu.shutdown().await;
    assert_eq!(cu.health().state, LifecycleState::Stopped);
}
