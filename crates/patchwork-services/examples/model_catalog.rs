use std::io::Write as _;

use patchwork_domain::provider::AgentKind;
use patchwork_services::core::provider::list_models;
use serde_json::{Map, Value, json};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut catalog = Map::new();
    for kind in AgentKind::ALL {
        let Value::String(id) = serde_json::to_value(kind)? else {
            return Err("an agent kind is not a string".into());
        };
        let models: Vec<Value> = list_models(kind)
            .into_iter()
            .map(|model| json!({"id": model.id, "label": model.label, "legacy": model.is_legacy}))
            .collect();
        catalog.insert(id, Value::Array(models));
    }
    let mut out = std::io::stdout().lock();
    writeln!(out, "{}", Value::Object(catalog))?;
    Ok(())
}
