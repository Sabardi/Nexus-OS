//! What the inspection page read in a browser.

use nexus_core::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const PAGE: &str = include_str!("../page/index.html");
pub const SCRIPT: &str = include_str!("../page/inspect.js");
const MAX_PROPERTIES: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Supported,
    Unsupported,
    Restricted,
    Unavailable,
    NotTested,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Navigator,
    Screen,
    Graphics,
    Audio,
    Fonts,
    Storage,
    Api,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Property {
    pub id: String,
    pub category: Category,
    pub status: Status,
    pub value: Value,
    /// How the value was obtained.
    pub method: String,
    pub limitation: Option<String>,
    pub at: String,
    /// Set by NEXUS, not by the page: the value was chosen, not measured.
    #[serde(default)]
    pub emulated: bool,
}

/// Read the answer of the page. It comes from a browser, so it is checked.
pub fn parse(body: &[u8]) -> Result<Vec<Property>> {
    let properties: Vec<Property> =
        serde_json::from_slice(body).map_err(|_| Error::invalid("the inspection result is damaged"))?;
    let ids_ok = properties.iter().all(|p| {
        (1..=40).contains(&p.id.len())
            && p.id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    });
    if properties.is_empty() || properties.len() > MAX_PROPERTIES || !ids_ok {
        return Err(Error::invalid("the inspection result is damaged"));
    }
    Ok(properties)
}

pub fn value<'a>(properties: &'a [Property], id: &str) -> Option<&'a Value> {
    properties.iter().find(|p| p.id == id && p.status == Status::Supported).map(|p| &p.value)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Relation {
    Same,
    Different,
    /// At least one browser does not have it.
    Unsupported,
    /// At least one side could not be measured.
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct Difference {
    pub id: String,
    pub category: Category,
    pub relation: Relation,
    pub first: Value,
    pub second: Value,
}

pub fn compare(first: &[Property], second: &[Property]) -> Vec<Difference> {
    let find = |all: &[Property], id: &str| all.iter().find(|p| p.id == id).cloned();
    let mut all: Vec<&Property> = first.iter().collect();
    all.extend(second.iter().filter(|p| !first.iter().any(|f| f.id == p.id)));
    all.into_iter()
        .map(|property| {
            let (a, b) = (find(first, &property.id), find(second, &property.id));
            let status = |p: &Option<Property>| p.as_ref().map_or(Status::NotTested, |p| p.status);
            let value = |p: &Option<Property>| p.as_ref().map_or(Value::Null, |p| p.value.clone());
            let relation = match (status(&a), status(&b)) {
                (Status::Supported, Status::Supported) if value(&a) == value(&b) => Relation::Same,
                (Status::Supported, Status::Supported) => Relation::Different,
                (Status::Unsupported, _) | (_, Status::Unsupported) => Relation::Unsupported,
                _ => Relation::Unknown,
            };
            Difference {
                id: property.id.clone(),
                category: property.category,
                relation,
                first: value(&a),
                second: value(&b),
            }
        })
        .collect()
}

#[cfg(test)]
pub(crate) fn property(id: &str, value: Value) -> Property {
    Property {
        id: id.into(),
        category: Category::Navigator,
        status: if value.is_null() { Status::Unsupported } else { Status::Supported },
        value,
        method: "test".into(),
        limitation: None,
        at: String::new(),
        emulated: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn answers_are_checked() {
        let good = json!([property("language", json!("id-ID"))]);
        assert_eq!(parse(good.to_string().as_bytes()).unwrap().len(), 1);
        for bad in ["[]", "{}", r#"[{"id":"x"}]"#, &good.to_string().replace("\"language\"", "\"<b>\"")] {
            assert!(parse(bad.as_bytes()).is_err(), "{bad}");
        }
    }

    #[test]
    fn comparison_separates_different_from_unknown() {
        let first =
            [property("a", json!(1)), property("b", json!(1)), property("c", json!(1)), property("d", json!(1))];
        let second = [property("a", json!(1)), property("b", json!(2)), property("c", Value::Null)];
        let relations: Vec<_> = compare(&first, &second).iter().map(|d| d.relation).collect();
        assert_eq!(relations, [Relation::Same, Relation::Different, Relation::Unsupported, Relation::Unknown]);
    }
}
