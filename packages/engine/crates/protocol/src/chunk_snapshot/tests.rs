use super::*;

#[test]
fn forged_envelope_cannot_decompress_beyond_protocol_bounds() {
    let decoded_over = SnapshotEnvelope {
        decoded_length: MAX_DECODED_SNAPSHOT + 1,
        compressed: vec![0],
    };
    assert_eq!(decoded_over.decompress(), Err(ProtocolError::FrameTooLarge));

    let compressed_over = SnapshotEnvelope {
        decoded_length: 1,
        compressed: vec![0; MAX_COMPRESSED_SNAPSHOT + 1],
    };
    assert_eq!(
        compressed_over.decompress(),
        Err(ProtocolError::FrameTooLarge)
    );
}

#[test]
fn one_shot_compression_rejects_oversized_requests() {
    assert_eq!(
        compress_logical(&vec![0; MAX_DECODED_SNAPSHOT + 1]),
        Err(ProtocolError::FrameTooLarge)
    );
    assert_eq!(
        compress_logical(&vec![0; MAX_COMPRESSED_SNAPSHOT]),
        Err(ProtocolError::FrameTooLarge)
    );
}

#[test]
fn window_preflight_checks_later_frames_too() {
    let mut frames = compress_logical(b"first").expect("first bounded frame");
    let mut second = compress_logical(b"second").expect("second bounded frame");
    assert_ne!(second[4] & 0x20, 0, "test frame is single-segment");
    second[4] &= !0x20;
    second.insert(5, 0x88);
    frames.extend(second);
    assert_eq!(
        preflight_zstd_windows(&frames),
        Err(ProtocolError::Integrity)
    );
}
