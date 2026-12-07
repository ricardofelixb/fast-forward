use ff_core::CommandError;

pub(crate) const VERSION: &str = env!("CARGO_PKG_VERSION");
const SOURCE: &str = include_str!("../skill/SKILL.md");
// Keep names sorted; these are also the names in the JSON manifest and error hint.
const REFERENCES: &[(&str, &str)] = &[];

pub(crate) fn text() -> String {
    SOURCE.replace("{{version}}", VERSION)
}

pub(crate) fn reference_names() -> impl Iterator<Item = &'static str> {
    REFERENCES.iter().map(|&(name, _)| name)
}

pub(crate) fn reference(name: &str) -> Result<&'static str, CommandError> {
    REFERENCES
        .iter()
        .find_map(|&(key, text)| (key == name).then_some(text))
        .ok_or_else(|| {
            let hint = if REFERENCES.is_empty() {
                "There are no bundled references.".to_owned()
            } else {
                format!(
                    "Available references: {}.",
                    reference_names().collect::<Vec<_>>().join(", ")
                )
            };
            CommandError::new(
                "unknown_reference",
                format!("Unknown skill reference {name:?}. {hint}"),
                hint,
            )
        })
}
