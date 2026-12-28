//! The request of `brain_delete`.

use lume_core::ipc::brain::BrainMemoryDeleteRequest;
use serde_json::json;

const PROJECT: &str = "/work/alpha";
const MEMORY: &str = "7a1b2c3d-4e5f-4a6b-8c7d-9e0f1a2b3c4d";

#[test]
fn the_project_and_the_memory_are_read_and_nothing_else_is_accepted() {
    let parsed = serde_json::from_value::<BrainMemoryDeleteRequest>(json!({
        "workspace": PROJECT,
        "memoryId": MEMORY,
    }))
    .expect("the request is valid");
    assert_eq!(parsed.workspace, PROJECT);
    assert_eq!(parsed.memory_id, MEMORY);

    let extra = json!({ "workspace": PROJECT, "memoryId": MEMORY, "force": true });
    assert!(
        serde_json::from_value::<BrainMemoryDeleteRequest>(extra).is_err(),
        "strict"
    );

    for missing in ["workspace", "memoryId"] {
        let mut value = json!({ "workspace": PROJECT, "memoryId": MEMORY });
        value.as_object_mut().expect("an object").remove(missing);
        assert!(
            serde_json::from_value::<BrainMemoryDeleteRequest>(value).is_err(),
            "without {missing}"
        );
    }

    let not_a_uuid = json!({ "workspace": PROJECT, "memoryId": "not-a-uuid" });
    assert!(serde_json::from_value::<BrainMemoryDeleteRequest>(not_a_uuid).is_err());
}
