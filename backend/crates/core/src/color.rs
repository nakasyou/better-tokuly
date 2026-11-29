//! Colours people choose (profile themes, channels, timetables).

/// `input` as the `#rrggbb` the API stores (lowercase, surrounding white
/// space ignored); `None` for anything else. The digits are read by
/// `csscolorparser` (CSS Color 4 hex notation); the other CSS forms
/// (`#rgb`, alpha, names, functions) are refused, since the contract is
/// six hex digits.
pub fn hex_rgb(input: &str) -> Option<String> {
    let input = input.trim();
    if input.len() != 7 || !input.starts_with('#') {
        return None;
    }
    let color = csscolorparser::parse(input).ok()?;
    Some(color.to_css_hex().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn six_hex_digits_are_lowercased() {
        assert_eq!(hex_rgb(" #A1b2C3 ").as_deref(), Some("#a1b2c3"));
        assert_eq!(hex_rgb("#000000").as_deref(), Some("#000000"));
        assert_eq!(hex_rgb("#FFFFFF").as_deref(), Some("#ffffff"));
    }

    #[test]
    fn other_forms_are_refused() {
        for bad in
            ["", "red", "pink", "#fff", "#12345", "#1234567", "#ff8800ff", "123456", "ff8800f", "#ggg000", "#gggggg"]
        {
            assert_eq!(hex_rgb(bad), None, "{bad}");
        }
    }
}
