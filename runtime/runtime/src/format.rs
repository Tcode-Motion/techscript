/// Unified numeric formatting for TechScript (`say`, string interpolation, `to_str`, `json.encode`).
pub fn format_float(f: f64) -> String {
    if f.is_nan() {
        return "NaN".to_string();
    }
    if f.is_infinite() {
        return if f.is_sign_positive() {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    if f == 0.0 {
        return "0".to_string();
    }
    let abs = f.abs();
    if (1e-6..1e13).contains(&abs) {
        let mut s = format!("{:.10}", f);
        if s.contains('.') {
            while s.ends_with('0') {
                s.pop();
            }
            if s.ends_with('.') {
                s.pop();
            }
        }
        if s == "-0" {
            return "0".to_string();
        }
        s
    } else {
        f.to_string()
    }
}

/// Formats a number with fixed decimal places and optional thousands separator.
pub fn format_number(f: f64, decimals: usize, sep: &str) -> String {
    if !f.is_finite() {
        return format_float(f);
    }
    let neg = f < 0.0;
    let abs = if f == 0.0 { 0.0 } else { f.abs() };
    let formatted = format!("{:.*}", decimals, abs);
    let (int_part, frac_part) = match formatted.split_once('.') {
        Some((i, fr)) => (i, Some(fr)),
        None => (formatted.as_str(), None),
    };

    let grouped = if sep.is_empty() || int_part.len() <= 3 {
        int_part.to_string()
    } else {
        let mut out = String::with_capacity(int_part.len() + int_part.len() / 3);
        let bytes = int_part.as_bytes();
        let rem = bytes.len() % 3;
        if rem > 0 {
            out.push_str(&int_part[..rem]);
        }
        for (idx, chunk) in bytes[rem..].chunks(3).enumerate() {
            if rem > 0 || idx > 0 {
                out.push_str(sep);
            }
            out.push_str(std::str::from_utf8(chunk).unwrap_or(""));
        }
        out
    };

    let mut res = String::new();
    if neg && (grouped != "0" || frac_part.map_or(false, |fr| fr.chars().any(|c| c != '0'))) {
        res.push('-');
    }
    res.push_str(&grouped);
    if let Some(fr) = frac_part {
        res.push('.');
        res.push_str(fr);
    }
    res
}
