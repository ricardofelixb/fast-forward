const SOURCE: &str = include_str!("../skill/SKILL.md");

pub(crate) fn text() -> String {
    SOURCE.replace("{{version}}", env!("CARGO_PKG_VERSION"))
}
