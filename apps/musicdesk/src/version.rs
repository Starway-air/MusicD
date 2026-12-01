//! Single implementation of the dotted version ordering used by the updater
//! and by package/plugin/workflow import conflict checks.
//!
//! Before this module existed, `update.rs` and `import_version.rs` each carried
//! their own parser with subtly different rules (the updater required at least
//! two numeric components, the importer accepted one). Keeping one parser means
//! "newer than the installed version" means exactly the same thing everywhere.

use std::cmp::Ordering;

/// Compares two versions.
///
/// Accepts a leading `v`/`V`, one or more numeric core components (missing
/// components count as zero), an optional `-prerelease` suffix and ignores
/// `+build` metadata. Returns `None` when either side is not a version, so
/// callers can keep their "unknown version" policy explicit.
pub(crate) fn compare(left: &str, right: &str) -> Option<Ordering> {
    let left = parse(left)?;
    let right = parse(right)?;
    Some(compare_parsed(&left, &right))
}

/// True when the whole string is a version this module can order.
pub(crate) fn is_valid(value: &str) -> bool {
    parse(value).is_some()
}

/// True when `remote` is strictly newer than `current`.
pub(crate) fn is_newer(remote: &str, current: &str) -> bool {
    compare(remote, current) == Some(Ordering::Greater)
}

/// True when importing `incoming` over `installed` needs explicit confirmation:
/// the contents differ and the incoming version is not strictly newer.
pub(crate) fn requires_override(incoming: &str, installed: &str, differs: bool) -> bool {
    differs && compare(incoming, installed) != Some(Ordering::Greater)
}

struct Version<'a> {
    core: Vec<u64>,
    prerelease: Option<&'a str>,
}

fn parse(value: &str) -> Option<Version<'_>> {
    let value = value.trim().trim_start_matches(['v', 'V']);
    let value = value.split('+').next()?;
    let (core, prerelease) = match value.split_once('-') {
        Some((core, prerelease)) => (core, Some(prerelease)),
        None => (value, None),
    };
    if core.is_empty() {
        return None;
    }
    let core = core
        .split('.')
        .map(|part| {
            if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            part.parse::<u64>().ok()
        })
        .collect::<Option<Vec<u64>>>()?;
    if prerelease.is_some_and(|prerelease| {
        prerelease.split('.').any(|identifier| {
            identifier.is_empty()
                || !identifier
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
    }) {
        return None;
    }
    Some(Version { core, prerelease })
}

fn compare_parsed(left: &Version<'_>, right: &Version<'_>) -> Ordering {
    let length = left.core.len().max(right.core.len());
    let mut left_core = left.core.clone();
    let mut right_core = right.core.clone();
    left_core.resize(length, 0);
    right_core.resize(length, 0);
    left_core
        .cmp(&right_core)
        .then_with(|| compare_prerelease(left.prerelease, right.prerelease))
}

fn compare_prerelease(left: Option<&str>, right: Option<&str>) -> Ordering {
    match (left, right) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(left), Some(right)) => compare_prerelease_identifiers(left, right),
    }
}

fn compare_prerelease_identifiers(left: &str, right: &str) -> Ordering {
    let mut left = left.split('.');
    let mut right = right.split('.');
    loop {
        match (left.next(), right.next()) {
            (None, None) => return Ordering::Equal,
            (Some(_), None) => return Ordering::Greater,
            (None, Some(_)) => return Ordering::Less,
            (Some(left), Some(right)) => {
                let order = match (left.parse::<u64>(), right.parse::<u64>()) {
                    (Ok(left), Ok(right)) => left.cmp(&right),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => left.cmp(right),
                };
                if order != Ordering::Equal {
                    return order;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{compare, is_newer, requires_override};
    use std::cmp::Ordering;

    #[test]
    fn updater_comparisons_are_preserved() {
        assert!(is_newer("v1.10.0", "1.9.9"));
        assert!(is_newer("1.0.0", "v1.0.0-rc.2"));
        assert!(is_newer("v1.0.0-rc.10", "v1.0.0-rc.2"));
        assert!(!is_newer("v1.0.0-rc.1", "1.0.0"));
        assert!(!is_newer("v1.0.0+other", "1.0.0"));
        assert!(!is_newer("release-nightly", "1.0.0"));
    }

    #[test]
    fn import_conflict_checks_are_preserved() {
        assert!(!requires_override("v1.10", "1.9.9", true));
        assert!(requires_override("1", "1.0.0+old", true));
        assert!(requires_override("1.0.0-rc.2", "1.0.0", true));
        assert!(!requires_override("1.0.0-rc.10", "1.0.0-rc.2", true));
        assert!(!requires_override("1.0.0", "1.0.0-rc.2", true));
        assert!(requires_override("nightly", "1", true));
        assert!(!requires_override("0.9", "1", false));
    }

    #[test]
    fn single_component_versions_match_zero_padded_forms() {
        assert_eq!(compare("1", "1.0.0"), Some(Ordering::Equal));
        assert_eq!(compare("1.0", "1"), Some(Ordering::Equal));
        assert_eq!(compare("v1", "1.0"), Some(Ordering::Equal));
        assert!(is_newer("1.0.1", "1"));
        assert!(!is_newer("1", "1.0.1"));
        assert!(requires_override("1", "1.0", true));
    }

    #[test]
    fn build_metadata_and_invalid_versions_are_handled() {
        assert_eq!(compare("1.2.3+build.7", "v1.2.3"), Some(Ordering::Equal));
        assert_eq!(compare("nightly", "1"), None);
        assert_eq!(compare("1.0.0-", "1.0.0"), None);
        assert_eq!(compare("1..0", "1.0"), None);
        assert!(requires_override("nightly", "nightly", true));
        assert!(!is_newer("nightly", "nightly"));
    }

    #[test]
    fn prerelease_identifiers_sort_like_semver() {
        assert!(is_newer("1.0.0-rc.10", "1.0.0-rc.9"));
        assert!(is_newer("1.0.0-rc.1.1", "1.0.0-rc.1"));
        assert!(is_newer("1.0.0-alpha.1", "1.0.0-alpha"));
        assert!(is_newer("1.0.0-alpha", "1.0.0-1"));
        assert!(!is_newer("1.0.0-alpha.1", "1.0.0-alpha.2"));
    }
}
