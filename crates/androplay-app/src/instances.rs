//! Instance lookup shared by every front-end.

use std::str::FromStr;

use androplay_core::InstanceConfig;
use anyhow::{bail, Result};
use uuid::Uuid;

/// Finds an instance by UUID or name (exact match first, then case-insensitive).
pub fn find_instance<'a>(
    instances: &'a [InstanceConfig],
    name_or_id: &str,
) -> Result<&'a InstanceConfig> {
    if let Ok(uuid) = Uuid::from_str(name_or_id.trim()) {
        if let Some(found) = instances.iter().find(|inst| inst.id == uuid) {
            return Ok(found);
        }
    }
    if let Some(exact) = instances.iter().find(|inst| inst.name == name_or_id) {
        return Ok(exact);
    }
    if let Some(ci) = instances
        .iter()
        .find(|inst| inst.name.eq_ignore_ascii_case(name_or_id))
    {
        return Ok(ci);
    }
    bail!("no instance found matching '{name_or_id}'")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_uuid_exact_and_case_insensitive() {
        let a = InstanceConfig::create_preset_gaming_portrait("Arena");
        let b = InstanceConfig::create_preset_gaming_portrait("Boss");
        let instances = vec![a.clone(), b];
        assert_eq!(
            find_instance(&instances, &a.id.to_string()).unwrap().name,
            "Arena"
        );
        assert_eq!(find_instance(&instances, "Arena").unwrap().name, "Arena");
        assert_eq!(find_instance(&instances, "arena").unwrap().name, "Arena");
        assert!(find_instance(&instances, "missing").is_err());
    }
}
