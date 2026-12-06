// An expected subset, not a second registry. A family marks an original library voice.
pub(super) const EXPECTED: &[(&str, &str, Option<&str>)] = &[
    ("init", "basic", None),
    ("warm-pad", "pad", None),
    ("sub-bass", "bass", None),
    ("pluck", "pluck", None),
    ("lead", "lead", None),
    ("keys", "keys", None),
    ("reed-bass", "bass", Some("hollow")),
    ("sinking-root", "bass", Some("motion")),
    ("felt-sub", "bass", Some("sine")),
    ("bitten-low", "bass", Some("driven")),
    ("twin-grain", "bass", Some("detuned")),
    ("hollow-step", "bass", Some("hollow")),
    ("round-knock", "bass", Some("percussive")),
    ("slow-throat", "bass", Some("motion")),
    ("restless-floor", "bass", Some("motion")),
];
