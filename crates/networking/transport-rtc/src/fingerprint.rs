//! The certificate fingerprint in an offer or answer.

use crate::{Error, FINGERPRINT_BYTES, Result};

/// Read the SHA-256 fingerprint of the certificate that a description names.
///
/// DTLS accepts a certificate that matches any one of several fingerprints, so there
/// would be no telling which of them the connection uses. There has to be exactly one. It
/// can be repeated, as each media section can have its own line.
pub(crate) fn read(sdp: &str) -> Result<[u8; FINGERPRINT_BYTES]> {
    let mut found = None;
    for line in sdp.split(['\r', '\n']) {
        let Some(value) = attribute(line.trim()) else {
            continue;
        };
        let fingerprint = parse(value).ok_or(Error::InvalidDescription(
            "a fingerprint is not a SHA-256 hash",
        ))?;
        if found.is_some_and(|found| found != fingerprint) {
            return Err(Error::InvalidDescription("it has several fingerprints"));
        }
        found = Some(fingerprint);
    }
    found.ok_or(Error::InvalidDescription("it has no fingerprint"))
}

/// What follows `a=fingerprint:`, in upper or lower case.
fn attribute(line: &str) -> Option<&str> {
    const NAME: &str = "a=fingerprint:";
    let name = line.get(..NAME.len())?;
    name.eq_ignore_ascii_case(NAME).then(|| &line[NAME.len()..])
}

/// Read `sha-256 AB:CD:…`.
fn parse(value: &str) -> Option<[u8; FINGERPRINT_BYTES]> {
    let (hash, digits) = value.trim().split_once(' ')?;
    if !hash.eq_ignore_ascii_case("sha-256") {
        return None;
    }
    let mut pairs = digits.trim().split(':');
    let mut fingerprint = [0; FINGERPRINT_BYTES];
    for byte in &mut fingerprint {
        let pair = pairs.next()?;
        // `from_str_radix` would also take a sign.
        if pair.len() != 2 || !pair.bytes().all(|digit| digit.is_ascii_hexdigit()) {
            return None;
        }
        *byte = u8::from_str_radix(pair, 16).ok()?;
    }
    pairs.next().is_none().then_some(fingerprint)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn line(byte: u8) -> String {
        let digits = vec![format!("{byte:02X}"); FINGERPRINT_BYTES].join(":");
        format!("a=fingerprint:sha-256 {digits}\r\n")
    }

    #[test]
    fn one_fingerprint_is_read_wherever_it_is() {
        let expected = Ok([0xAB; FINGERPRINT_BYTES]);
        let one = line(0xAB);
        assert_eq!(read(&format!("v=0\r\n{one}m=application\r\n")), expected);
        assert_eq!(read(&format!("v=0\r\nm=application\r\n{one}")), expected);
        assert_eq!(read(&format!("{one}m=application\r\n{one}")), expected);
        assert_eq!(read(&one.to_lowercase()), expected);
    }

    #[test]
    fn anything_unclear_is_refused() {
        let good = line(1);
        let bad = [
            String::new(),
            "v=0\r\nm=application\r\n".to_owned(),
            format!("{good}{}", line(2)),
            format!("{good}a=fingerprint:sha-1 01:02\r\n"),
            good.replace("sha-256", "sha-512"),
            good.replace("sha-256 ", ""),
            good.replacen("01:", "", 1),
            good.replacen("01:", "01:01:", 1),
            good.replacen("01:", "+1:", 1),
            good.replacen("01:", "zz:", 1),
            good.replacen("01:", "é:", 1),
        ];
        for sdp in bad {
            assert!(
                matches!(read(&sdp), Err(Error::InvalidDescription(_))),
                "{sdp}"
            );
        }
    }
}
