/// A terminal's id as its `terminal/<id>` stream and the terminal list name
/// it: 32 lowercase hexadecimal digits.
pub fn name_of(id: u128) -> String {
    format!("{id:032x}")
}

/// The terminal a name given by [`name_of`] stands for; `None` for any
/// other text. Exactly one spelling is taken, so one terminal never has two
/// stream names.
pub fn id_of(name: &str) -> Option<u128> {
    let plain = name.len() == 32
        && name
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    plain.then(|| u128::from_str_radix(name, 16).ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_32_lowercase_hexadecimal_digits_and_reads_back() {
        let id = 0x0123_4567_89ab_cdef_u128;

        let name = name_of(id);

        assert_eq!(name, "00000000000000000123456789abcdef");
        assert_eq!(id_of(&name), Some(id));
    }

    #[test]
    fn any_other_spelling_names_no_terminal() {
        for name in [
            "",
            "123456789abcdef",
            "0000000000000000123456789ABCDEF0",
            "0000000000000000123456789abcdef00",
            "+000000000000000123456789abcdef0",
            "000000000000000/123456789abcdef0",
        ] {
            assert_eq!(id_of(name), None, "{name}");
        }
    }
}
