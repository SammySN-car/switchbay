//! Named-pipe frame codec (C-01): decoding arbitrary bytes never panics, and every frame it
//! accepts re-encodes to bytes that decode to the same frame.
#![no_main]
use bytes::BytesMut;
use libfuzzer_sys::fuzz_target;
use sb_ipc::frame::{decode_frame, encode_frame};

fuzz_target!(|data: &[u8]| {
    let mut src = BytesMut::from(data);
    while let Ok(Some(frame)) = decode_frame(&mut src) {
        let mut out = BytesMut::new();
        encode_frame(&frame, &mut out).expect("a decoded frame re-encodes");
        let again = decode_frame(&mut out)
            .expect("re-encoded frame decodes")
            .expect("re-encoded frame is complete");
        assert_eq!(again, frame);
        assert!(out.is_empty());
    }
});
