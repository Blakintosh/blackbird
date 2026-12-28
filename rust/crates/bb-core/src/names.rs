//! Map and mod folder names: the one rule set shared by New, Rename and Duplicate (BB-OPS-03), and the
//! token replacer Rename and Duplicate use inside files and file names (BB-OPS-04/05).
//!
//! Ported from `Models/ProjectNameRules.cs` and `MainWindowViewModel.ProjectTokenReplacer`.

pub const MAX_LENGTH: usize = 64;
pub const MAP_PREFIXES: [&str; 2] = ["zm_", "mp_"];

/// The built-in maps a project may not be named after.
pub const BUILT_IN_MAPS: [&str; 40] = [
    "mp_aerospace",
    "mp_apartments",
    "mp_arena",
    "mp_banzai",
    "mp_biodome",
    "mp_chinatown",
    "mp_city",
    "mp_conduit",
    "mp_crucible",
    "mp_cryogen",
    "mp_ethiopia",
    "mp_freerun_01",
    "mp_freerun_02",
    "mp_freerun_03",
    "mp_freerun_04",
    "mp_havoc",
    "mp_infection",
    "mp_kung_fu",
    "mp_metro",
    "mp_miniature",
    "mp_nuketown_x",
    "mp_redwood",
    "mp_rise",
    "mp_rome",
    "mp_ruins",
    "mp_sector",
    "mp_shrine",
    "mp_skyjacked",
    "mp_spire",
    "mp_stronghold",
    "mp_veiled",
    "mp_waterpark",
    "mp_western",
    "zm_castle",
    "zm_factory",
    "zm_genesis",
    "zm_island",
    "zm_levelcommon",
    "zm_stalingrad",
    "zm_zod",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NameKind {
    Map,
    Mod,
}

/// The map's prefix folder ("zm", "mp") under map_source and share\raw\maps.
pub fn map_prefix_folder(map_name: &str) -> &str {
    map_name.get(..2).unwrap_or(map_name)
}

/// "zm_" or "mp_" when the name carries one (case-insensitive), otherwise None.
pub fn map_prefix_of(name: &str) -> Option<&'static str> {
    MAP_PREFIXES.into_iter().find(|p| name.len() >= p.len() && name[..p.len()].eq_ignore_ascii_case(p))
}

/// The prefix a map made from a Mod Tools template must use ("ZM Mod Level" → "zm_").
pub fn map_prefix_for_template(template_name: &str) -> Option<&'static str> {
    MAP_PREFIXES.into_iter().find(|p| template_name.len() >= 2 && template_name[..2].eq_ignore_ascii_case(&p[..2]))
}

fn is_valid_pattern(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some('a'..='z')) && chars.all(|c| matches!(c, 'a'..='z' | '0'..='9' | '_'))
}

/// Why `name` can't be used, or None when it can. Messages are the C# app's, word for word.
///
/// `required_map_prefix`: for maps, the prefix the name must keep (None accepts either).
/// `current`: the project being renamed, which doesn't clash with itself.
pub fn validate<'a>(
    name: &str,
    kind: NameKind,
    required_map_prefix: Option<&str>,
    existing: impl IntoIterator<Item = (NameKind, &'a str)>,
    current: Option<&str>,
) -> Option<String> {
    if name.is_empty() {
        return Some("Enter a name.".into());
    }
    if name.chars().count() > MAX_LENGTH {
        return Some(format!("Use {MAX_LENGTH} characters or fewer."));
    }
    if !is_valid_pattern(name) {
        return Some("Use lowercase letters, numbers and underscores, starting with a letter.".into());
    }
    if kind == NameKind::Map {
        let prefix = map_prefix_of(name);
        let wrong = match (prefix, required_map_prefix) {
            (None, _) => true,
            (Some(p), Some(required)) => p != required,
            (Some(_), None) => false,
        };
        if wrong {
            return Some(match required_map_prefix {
                None => "Map names start with “zm_” or “mp_”.".into(),
                Some(required) => format!("This map's name must start with “{required}”."),
            });
        }
        if let Some(p) = prefix
            && name.len() == p.len()
        {
            return Some(format!("Add a name after “{p}”."));
        }
        if BUILT_IN_MAPS.iter().any(|m| m.eq_ignore_ascii_case(name)) {
            return Some("That name belongs to a built-in map.".into());
        }
    }
    let clash = existing.into_iter().find(|(other_kind, other)| {
        let is_self = *other_kind == kind && current.is_some_and(|c| c.eq_ignore_ascii_case(other));
        !is_self && other.eq_ignore_ascii_case(name)
    });
    clash
        .map(|(k, other)| format!("A {} named {other} already exists.", if k == NameKind::Map { "map" } else { "mod" }))
}

/// Replaces a project name only where it stands on its own: renaming `zm_test` touches `zm_test.gsc` and
/// `zm_test_fx` but not `zm_testing_util`. Letters and digits continue a word; underscores and punctuation don't.
/// An all-caps occurrence (a `#define`, say) stays all-caps.
#[derive(Clone, Debug)]
pub struct TokenReplacer {
    source: String,
    target: String,
    upper_target: String,
    target_is_upper: bool,
}

impl TokenReplacer {
    pub fn new(source: &str, target: &str) -> Self {
        TokenReplacer {
            source: source.to_string(),
            target: target.to_string(),
            upper_target: target.to_uppercase(),
            target_is_upper: is_all_upper(target),
        }
    }

    /// `value` with every standalone occurrence replaced. Returns the input unchanged (no allocation of a
    /// different string) when nothing matched, so callers can skip writing files that didn't change.
    pub fn replace(&self, value: &str) -> String {
        if self.source.is_empty() {
            return value.to_string();
        }
        let hay = value.as_bytes();
        let needle = self.source.as_bytes();
        let mut out = String::with_capacity(value.len());
        let mut last = 0;
        let mut i = 0;
        while i + needle.len() <= hay.len() {
            let candidate = &hay[i..i + needle.len()];
            let boundary_before = i == 0 || !hay[i - 1].is_ascii_alphanumeric();
            let boundary_after = i + needle.len() == hay.len() || !hay[i + needle.len()].is_ascii_alphanumeric();
            if boundary_before
                && boundary_after
                && candidate.eq_ignore_ascii_case(needle)
                && value.is_char_boundary(i)
                && value.is_char_boundary(i + needle.len())
            {
                out.push_str(&value[last..i]);
                let matched = &value[i..i + needle.len()];
                out.push_str(if is_all_upper(matched) && !self.target_is_upper {
                    &self.upper_target
                } else {
                    &self.target
                });
                i += needle.len();
                last = i;
            } else {
                i += 1;
            }
        }
        out.push_str(&value[last..]);
        out
    }

    pub fn matches(&self, value: &str) -> bool {
        self.replace(value) != value
    }
}

fn is_all_upper(value: &str) -> bool {
    value.chars().any(char::is_alphabetic) && !value.chars().any(char::is_lowercase)
}

/// Replaces characters Windows doesn't allow in a file name with `_` (BB-OPS-09: the one copy).
pub fn safe_file_name(name: &str) -> String {
    name.chars().map(|c| if c < ' ' || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXISTING: [(NameKind, &str); 2] = [(NameKind::Map, "zm_castle_redux"), (NameKind::Mod, "castle_weapons")];

    #[test]
    fn bb_ops_03_name_rules_match_the_csharp_messages() {
        let v = |name: &str, kind, req| validate(name, kind, req, EXISTING, None);
        assert_eq!(v("", NameKind::Map, None).as_deref(), Some("Enter a name."));
        assert_eq!(v(&"a".repeat(65), NameKind::Mod, None).as_deref(), Some("Use 64 characters or fewer."));
        assert_eq!(
            v("Zm_x", NameKind::Map, None).as_deref(),
            Some("Use lowercase letters, numbers and underscores, starting with a letter.")
        );
        assert_eq!(
            v("1map", NameKind::Mod, None).as_deref(),
            Some("Use lowercase letters, numbers and underscores, starting with a letter.")
        );
        assert_eq!(v("castle", NameKind::Map, None).as_deref(), Some("Map names start with “zm_” or “mp_”."));
        assert_eq!(
            v("mp_castle2", NameKind::Map, Some("zm_")).as_deref(),
            Some("This map's name must start with “zm_”.")
        );
        assert_eq!(v("zm_", NameKind::Map, None).as_deref(), Some("Add a name after “zm_”."));
        assert_eq!(v("zm_zod", NameKind::Map, None).as_deref(), Some("That name belongs to a built-in map."));
        assert_eq!(v("castle_weapons", NameKind::Map, None).as_deref(), Some("Map names start with “zm_” or “mp_”."));
        assert_eq!(
            v("castle_weapons", NameKind::Mod, None).as_deref(),
            Some("A mod named castle_weapons already exists.")
        );
        assert_eq!(
            v("zm_castle_redux", NameKind::Map, None).as_deref(),
            Some("A map named zm_castle_redux already exists.")
        );
        assert_eq!(v("zm_castle_ii", NameKind::Map, Some("zm_")), None);
        // Renaming a project to itself (or its own case) isn't a clash.
        assert_eq!(validate("zm_castle_redux", NameKind::Map, None, EXISTING, Some("zm_castle_redux")), None);
        // A mod and a map can't share a name either.
        assert_eq!(
            validate("castle_weapons", NameKind::Mod, None, [(NameKind::Map, "castle_weapons")], None).as_deref(),
            Some("A map named castle_weapons already exists.")
        );
    }

    #[test]
    fn bb_ops_03_prefix_helpers() {
        assert_eq!(map_prefix_for_template("ZM Mod Level"), Some("zm_"));
        assert_eq!(map_prefix_for_template("MP Mod Level"), Some("mp_"));
        assert_eq!(map_prefix_for_template("Other"), None);
        assert_eq!(map_prefix_folder("zm_castle"), "zm");
    }

    #[test]
    fn bb_ops_04_token_replacer_respects_word_boundaries_and_caps() {
        let t = TokenReplacer::new("zm_test", "zm_castle");
        assert_eq!(t.replace("zm_test.gsc"), "zm_castle.gsc");
        assert_eq!(t.replace("zm_test_fx"), "zm_castle_fx");
        assert_eq!(t.replace("zm_testing_util"), "zm_testing_util");
        assert_eq!(t.replace("#define ZM_TEST 1"), "#define ZM_CASTLE 1");
        assert_eq!(t.replace("Zm_Test"), "zm_castle");
        assert_eq!(t.replace("a zm_test b zm_test"), "a zm_castle b zm_castle");
        assert_eq!(t.replace("xzm_test"), "xzm_test");
        assert_eq!(t.replace("é zm_test é"), "é zm_castle é");
        assert!(!t.matches("nothing here"));
    }
}
