//! Regression tests: byte needles on `StringQueue` must not split chars, and queue hex dumps must match nom.
#![cfg(all(feature = "nom_7", feature = "queue"))]
use nom_7 as nom;
use bytedata::{ByteData, StringQueue, StringData, ByteQueue};
fn sq(parts: &[&'static str]) -> StringQueue<'static> { let mut q = StringQueue::new(); for p in parts { q.push_back(StringData::from_static(p)); } q }
#[test]
fn byte_needles_do_not_panic() {
    type E<'a> = nom::error::Error<StringQueue<'a>>;
    assert!(nom::bytes::complete::tag::<_, _, E>(&b"\xC3"[..])(sq(&["é"])).is_err());
    assert!(nom::bytes::complete::tag::<_, _, E>(&b"\xE2\x82"[..])(sq(&["€x"])).is_err());
    assert!(nom::bytes::complete::tag_no_case::<_, _, E>(&b"\xC3"[..])(sq(&["é"])).is_err());
    assert!(nom::bytes::complete::tag::<_, _, E>(ByteData::from_static(b"\xC3"))(sq(&["é"])).is_err());
    assert!(nom::bytes::complete::take_until::<_, _, E>(&b"\xA9"[..])(sq(&["aéb"])).is_err());
    // valid needles still work, also across chunks
    let (rest, m) = nom::bytes::complete::tag::<_, _, E>("é".as_bytes())(sq(&["é", "x"])).unwrap();
    assert_eq!((m.to_string(), rest.to_string()), ("é".into(), "x".into()));
    let (rest, m) = nom::bytes::complete::take_until::<_, _, E>("é".as_bytes())(sq(&["ab", "cé"])).unwrap();
    assert_eq!((m.to_string(), rest.to_string()), ("abc".into(), "é".into()));
}
#[test]
fn hex_matches_nom() {
    use nom::HexDisplay;
    let s = "héllo wörld, this is a test \u{1F600} with\ttabs\n";
    let q = sq(&["hé", "llo wö", "rld, this is a test \u{1F600} with\ttabs\n"]);
    for cs in [1, 3, 8, 16] { for from in [0, 3, 8, 100] {
        assert_eq!(q.to_hex_from(cs, from), s.as_bytes().to_hex_from(cs, from));
        let mut bq = ByteQueue::new(); bq.push_back(ByteData::from_static(&s.as_bytes()[..5])); bq.push_back(ByteData::from_static(&s.as_bytes()[5..]));
        assert_eq!(bq.to_hex_from(cs, from), s.as_bytes().to_hex_from(cs, from));
    }}
}
