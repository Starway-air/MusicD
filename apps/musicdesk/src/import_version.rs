use std::cmp::Ordering;

pub(crate) fn requires_override(incoming: &str, installed: &str, differs: bool) -> bool {
    differs && precedence(incoming, installed) != Some(Ordering::Greater)
}

fn precedence(incoming: &str, installed: &str) -> Option<Ordering> {
    struct Version<'a> {
        core: Vec<u64>,
        prerelease: Option<&'a str>,
    }
    fn parse(value: &str) -> Option<Version<'_>> {
        let value = value.trim().trim_start_matches(['v', 'V']);
        let value = value.split('+').next()?;
        let (core, prerelease) = value
            .split_once('-')
            .map_or((value, None), |(core, suffix)| (core, Some(suffix)));
        let core = core
            .split('.')
            .map(str::parse)
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        if prerelease.is_some_and(|suffix| {
            suffix.split('.').any(|part| {
                part.is_empty()
                    || !part
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            })
        }) {
            return None;
        }
        Some(Version { core, prerelease })
    }
    let mut incoming = parse(incoming)?;
    let mut installed = parse(installed)?;
    let len = incoming.core.len().max(installed.core.len());
    incoming.core.resize(len, 0);
    installed.core.resize(len, 0);
    Some(incoming.core.cmp(&installed.core).then_with(|| {
        match (incoming.prerelease, installed.prerelease) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(incoming), Some(installed)) => {
                let mut incoming = incoming.split('.');
                let mut installed = installed.split('.');
                loop {
                    let order = match (incoming.next(), installed.next()) {
                        (None, None) => break Ordering::Equal,
                        (Some(_), None) => break Ordering::Greater,
                        (None, Some(_)) => break Ordering::Less,
                        (Some(left), Some(right)) => {
                            match (left.parse::<u64>(), right.parse::<u64>()) {
                                (Ok(left), Ok(right)) => left.cmp(&right),
                                (Ok(_), Err(_)) => Ordering::Less,
                                (Err(_), Ok(_)) => Ordering::Greater,
                                _ => left.cmp(right),
                            }
                        }
                    };
                    if order != Ordering::Equal {
                        break order;
                    }
                }
            }
        }
    }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn version_precedence_and_conflicts() {
        use super::requires_override;
        assert!(!requires_override("v1.10", "1.9.9", true));
        assert!(requires_override("1", "1.0.0+old", true));
        assert!(requires_override("1.0.0-rc.2", "1.0.0", true));
        assert!(!requires_override("1.0.0-rc.10", "1.0.0-rc.2", true));
        assert!(!requires_override("1.0.0", "1.0.0-rc.2", true));
        assert!(requires_override("nightly", "1", true));
        assert!(!requires_override("0.9", "1", false));
    }
}
