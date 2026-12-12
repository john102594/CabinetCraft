//! Lengths in the printed documents: centimetres with one decimal and a decimal comma.

/// A length in centimetres with one decimal: 1200 mm → "120,0", 441 mm → "44,1", 15 mm → "1,5".
pub fn cm(v: f64) -> String {
    let c = v.round() / 10.0;
    format!("{c:.1}").replace('.', ",")
}

#[cfg(test)]
mod tests {
    use super::cm;

    #[test]
    fn centimetres_keep_one_decimal() {
        assert_eq!(cm(1200.0), "120,0");
        assert_eq!(cm(441.0), "44,1");
        assert_eq!(cm(15.0), "1,5");
        assert_eq!(cm(10.0), "1,0");
        assert_eq!(cm(5.0), "0,5");
        assert_eq!(cm(0.0), "0,0");
        assert_eq!(cm(1868.0000001), "186,8");
    }
}
