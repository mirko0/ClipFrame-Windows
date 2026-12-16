//! Version numbers as people read them.

/// `version` without a `.0` patch number: `2.1.0` reads `2.1`, `2.1.3` stays as it is.
/// The full three-part number is still what Cargo, the installer and update checks use.
pub fn short(version: &str) -> &str {
    match version.strip_suffix(".0") {
        Some(rest) if rest.matches('.').count() == 1 => rest,
        _ => version,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_only_a_zero_patch() {
        assert_eq!(short("2.1.0"), "2.1");
        assert_eq!(short("2.1.3"), "2.1.3");
        assert_eq!(short("2.0.0"), "2.0");
        assert_eq!(short("10.0"), "10.0");
        assert_eq!(short("2.10.0-beta"), "2.10.0-beta");
    }
}
