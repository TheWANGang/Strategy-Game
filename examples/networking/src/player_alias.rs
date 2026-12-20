pub(crate) const MAX_PLAYER_ALIAS_CHARS: usize = 31;

pub(crate) fn normalize_alias(value: &str) -> Result<String, String> {
    let alias = value.trim();
    if alias.is_empty() {
        return Err("Player alias cannot be empty.".to_owned());
    }
    if alias.chars().count() > MAX_PLAYER_ALIAS_CHARS {
        return Err(format!(
            "Player alias must be at most {MAX_PLAYER_ALIAS_CHARS} characters."
        ));
    }
    if alias.chars().any(char::is_control) {
        return Err("Player alias cannot contain control characters.".to_owned());
    }
    Ok(alias.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_alias_and_accepts_up_to_31_unicode_characters() {
        let alias = "  ".to_owned() + &"界".repeat(MAX_PLAYER_ALIAS_CHARS) + "  ";
        assert_eq!(
            normalize_alias(&alias).expect("valid alias"),
            "界".repeat(MAX_PLAYER_ALIAS_CHARS)
        );
    }

    #[test]
    fn rejects_empty_long_and_control_character_aliases() {
        assert!(normalize_alias("  ").is_err());
        assert!(normalize_alias(&"a".repeat(MAX_PLAYER_ALIAS_CHARS + 1)).is_err());
        assert!(normalize_alias("player\none").is_err());
    }
}
