use protocol::ProtocolError;

const SENTINEL: u8 = 0xa5;

trait EncodeCandidate {
    fn call(&self, dst: &mut [u8]) -> Result<usize, ProtocolError>;
}

impl<F> EncodeCandidate for F
where
    F: Fn(&mut [u8]) -> Result<usize, ProtocolError>,
{
    fn call(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        self(dst)
    }
}

pub(crate) struct EncodeInto<'a>(Box<dyn EncodeCandidate + 'a>);

impl<'a> EncodeInto<'a> {
    pub(crate) fn new<F>(encode_into: F) -> Self
    where
        F: Fn(&mut [u8]) -> Result<usize, ProtocolError> + 'a,
    {
        Self(Box::new(encode_into))
    }

    pub(crate) fn call(&self, dst: &mut [u8]) -> Result<usize, ProtocolError> {
        self.0.call(dst)
    }
}

pub(crate) struct InvalidValueBatchCase<'a> {
    pub(crate) label: &'a str,
    pub(crate) error: ProtocolError,
    pub(crate) needed: usize,
    pub(crate) encoders: Vec<EncodeInto<'a>>,
}

pub(crate) struct InvalidValueCase<'a> {
    pub(crate) label: &'a str,
    pub(crate) error: ProtocolError,
    pub(crate) needed: usize,
    pub(crate) encode_into: EncodeInto<'a>,
}

pub(crate) struct ShortDestinationCase<'a> {
    pub(crate) label: &'a str,
    pub(crate) length: usize,
    pub(crate) encode_into: EncodeInto<'a>,
}

pub(crate) struct OwnedDecodeCase<'a> {
    pub(crate) label: &'a str,
    pub(crate) payload: Vec<u8>,
    pub(crate) decode: fn(&[u8]) -> Result<(), ProtocolError>,
}

pub(crate) struct BorrowedDecodeCase<'a> {
    pub(crate) label: &'a str,
    pub(crate) payload: &'a [u8],
    pub(crate) decode: fn(&[u8]) -> Result<(), ProtocolError>,
}

pub(crate) struct RoundTrip<'a, V, L, I, E, D, R, Q> {
    pub(crate) label: &'a str,
    pub(crate) noun: &'a str,
    pub(crate) payload: &'a [u8],
    pub(crate) validate: V,
    pub(crate) encoded_len: L,
    pub(crate) encode_into: I,
    pub(crate) encode: E,
    pub(crate) decode: D,
    pub(crate) re_encode: R,
    pub(crate) equals: Q,
}

pub(crate) fn assert_round_trip<V, L, I, E, D, R, Q>(case: RoundTrip<'_, V, L, I, E, D, R, Q>)
where
    V: FnOnce() -> Result<(), ProtocolError>,
    L: FnOnce() -> Result<usize, ProtocolError>,
    I: Fn(&mut [u8]) -> Result<usize, ProtocolError>,
    E: FnOnce() -> Result<Vec<u8>, ProtocolError>,
    D: Fn(&[u8]) -> Result<(), ProtocolError>,
    R: FnOnce() -> Result<Vec<u8>, ProtocolError>,
    Q: FnOnce() -> bool,
{
    let RoundTrip {
        label,
        noun,
        payload,
        validate,
        encoded_len,
        encode_into,
        encode,
        decode,
        re_encode,
        equals,
    } = case;
    validate().unwrap_or_else(|err| panic!("{label}: valid {noun} fails validation: {err:?}"));
    let length = encoded_len().unwrap_or_else(|err| panic!("{label}: encoded_len fails: {err:?}"));
    assert_eq!(
        length,
        payload.len(),
        "{label}: encoded_len disagrees with the reviewed payload"
    );

    let mut exact = vec![0u8; length];
    let written =
        encode_into(&mut exact).unwrap_or_else(|err| panic!("{label}: encode_into fails: {err:?}"));
    assert_eq!(
        written, length,
        "{label}: encode_into reports a short write"
    );
    assert_eq!(
        exact, payload,
        "{label}: encode_into published unexpected bytes"
    );

    let mut padded = vec![SENTINEL; length + 3];
    let written = encode_into(&mut padded)
        .unwrap_or_else(|err| panic!("{label}: padded encode_into fails: {err:?}"));
    assert_eq!(
        written, length,
        "{label}: padded write reports a short length"
    );
    assert_eq!(
        &padded[..length],
        payload,
        "{label}: padded prefix differs from the reviewed payload"
    );
    assert!(
        padded[length..].iter().all(|byte| *byte == SENTINEL),
        "{label}: padded write touched bytes beyond the record"
    );

    let allocated = encode().unwrap_or_else(|err| panic!("{label}: encode fails: {err:?}"));
    assert_eq!(
        allocated, payload,
        "{label}: encode disagrees with encode_into"
    );

    decode(payload).unwrap_or_else(|err| panic!("{label}: decode fails: {err:?}"));
    assert!(
        equals(),
        "{label}: decoded {noun} differs from the encoded one"
    );
    let reencoded = re_encode().unwrap_or_else(|err| panic!("{label}: re-encode fails: {err:?}"));
    assert_eq!(
        reencoded, payload,
        "{label}: re-encoded payload differs from the reviewed bytes"
    );
}
