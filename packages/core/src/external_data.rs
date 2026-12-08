use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// What the source of an imported transaction said about it, kept beside the transaction so
/// rules can match on it (`external_data.category in ['Bakeries', 'Cafes and restaurants']`).
///
/// A **curated** subset, not the provider's payload: only classification fields, never the
/// identifying ones (counterparty account numbers, particulars, references). Keys are this
/// type's spelling, so an upstream rename is fixed in its adapter rather than breaking every
/// rule that names the key.
///
/// Every field is optional except `source`: a rule reading a key the source did not send
/// gets `null`, which compares unequal to any string rather than failing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ExternalData {
    /// The adapter that produced it: `akahu`, `asb`, `sharesies`.
    pub source: String,
    /// The source's own transaction type, as it spells it (Akahu's `EFTPOS`, ASB's `INT`).
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The source's category (Akahu's NZFCC name, e.g. "Cafes and restaurants").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// The broader group the category sits in (e.g. "Lifestyle").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// The source's merchant name. Distinct from the transaction's own `merchant`, which is
    /// what Sure resolved it to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merchant: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merchant_website: Option<String>,
}

impl ExternalData {
    /// Data from `source` with nothing else filled in yet.
    pub fn from_source(source: impl Into<String>) -> Self {
        Self {
            source: source.into(),
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialises_with_the_rule_facing_spelling_and_omits_absent_keys() {
        let data = ExternalData {
            kind: Some("EFTPOS".into()),
            category: Some("Bakeries".into()),
            ..ExternalData::from_source("akahu")
        };
        assert_eq!(
            serde_json::to_value(&data).unwrap(),
            serde_json::json!({"source": "akahu", "type": "EFTPOS", "category": "Bakeries"})
        );
        let back: ExternalData =
            serde_json::from_str(r#"{"source":"akahu","type":"EFTPOS","category":"Bakeries"}"#)
                .unwrap();
        assert_eq!(back, data);
    }
}
