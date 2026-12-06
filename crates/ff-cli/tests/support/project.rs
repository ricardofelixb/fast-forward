//! A saved project with no tracks, for tests that build their own track layout.

pub(crate) fn save_empty(path: &std::path::Path) {
    let name = path
        .file_stem()
        .expect("project filename")
        .to_string_lossy();
    ff_core::Project::new(name)
        .save(path)
        .expect("save empty project fixture");
}
