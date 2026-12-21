use super::*;
use hyper::HeaderMap;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn frame(kind: u8, flags: u8, stream: u8, payload: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0, 0, payload.len() as u8, kind, flags, 0, 0, 0, stream];
    bytes.extend_from_slice(payload);
    bytes
}

#[test]
fn never_indexed_duplicate_survives_continuation_and_table_reuse() {
    let mut wire = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n".to_vec();
    // Padding + priority. Insert x:a, then mark only x:b never indexed
    // with a dynamic name reference split across the continuation.
    wire.extend(frame(
        1,
        0x28,
        1,
        b"\x01\0\0\0\0\x10\x82\x40\x01x\x01a\x1f\0",
    ));
    wire.extend(frame(9, 4, 1, b"\x2f\x01b"));
    wire.extend(frame(0, 0, 1, &frame(1, 4, 3, b"\x82\x10\x01x\x01c")));
    wire.extend(frame(1, 4, 3, b"\x82\xbe"));
    let mut headers = HeaderMap::new();
    headers.append("x", HeaderValue::from_static("a"));
    headers.append("x", HeaderValue::from_static("b"));
    for split in 0..=wire.len() {
        let (mut transport, marks) = observe((), true);
        let observer = transport.observer.as_mut().expect("observer");
        observer.read(&wire[..split]).expect("start");
        observer.read(&wire[split..]).expect("end");
        assert_eq!(marks.order(3, Kind::Request), [":method", "x"]);
        assert!(marks.take(3, Kind::Request, &headers).is_empty());
        assert_eq!(marks.order(1, Kind::Request), [":method", "x", "x"]);
        assert_eq!(marks.take(1, Kind::Request, &headers), ["x"]);
    }
}

#[tokio::test]
async fn repeated_literal_moves_without_changing_dynamic_indices() {
    reordered_after(&[], 0).await;
}

#[tokio::test]
async fn fragmented_information_does_not_consume_final_order() {
    let mut prefix = frame(1, 0, 1, b"\x08\x03");
    prefix.extend(frame(9, 4, 1, b"103"));
    prefix.extend(frame(1, 4, 1, b"\x08\x03102"));
    reordered_after(&prefix, 2).await;
}

async fn reordered_after(prefix: &[u8], interim: usize) {
    let (sender, mut reader) = tokio::io::duplex(2);
    let (mut writer, marks) = observe(sender, true);
    let mut fields = HeaderMap::new();
    for (k, v) in [("a", "1"), ("a", "2"), ("b", "3")] {
        fields.append(k, HeaderValue::from_static(v));
    }
    for _ in 0..interim {
        marks.interim(1);
    }
    marks.send(1, &["a".into(), "b".into(), "a".into()], &fields, false);
    // Status 200, incremental a:1, never indexed a:2 (index 62),
    // incremental b:3. Moving the second a past b changes index 62.
    let mut wire = frame(1, 4, 1, b"\x88\x40\x01a\x011\x1f\x2f\x012\x40\x01b\x013");
    let data = frame(0, 1, 1, b"\x88\xbe");
    wire.extend_from_slice(&data);
    let follow = frame(1, 5, 3, b"\x88\xbe\xbf");
    wire.extend_from_slice(&follow);
    let mut result = Vec::new();
    let ((), n) = tokio::join!(
        async {
            for part in prefix.chunks(2).chain(wire.chunks(2)) {
                writer.write_all(part).await.expect("short write");
            }
            writer.shutdown().await.expect("shutdown");
        },
        reader.read_to_end(&mut result)
    );
    assert_eq!(n.expect("read"), result.len());
    assert!(result.starts_with(prefix));
    let result = &result[prefix.len()..];
    let len = 9 + result[2] as usize;
    assert_eq!(&result[len..], [data, follow].concat());
    let mut decoder = Decoder::new(4096, LIST_LIMIT);
    let mut decoded = vec![];
    decoder
        .decode(&result[9..len], &mut |k, v| {
            decoded.push((k.to_vec(), v.to_vec()))
        })
        .expect("first");
    assert_eq!(
        decoded[1..],
        [
            (b"a".to_vec(), b"1".to_vec()),
            (b"b".to_vec(), b"3".to_vec()),
            (b"a".to_vec(), b"2".to_vec())
        ]
    );
    decoded.clear();
    decoder
        .decode(&result[result.len() - 3..], &mut |k, v| {
            decoded.push((k.to_vec(), v.to_vec()))
        })
        .expect("second");
    assert_eq!(
        decoded[1..],
        [
            (b"b".to_vec(), b"3".to_vec()),
            (b"a".to_vec(), b"1".to_vec())
        ]
    );
}

#[test]
fn automatic_cookie_threshold_and_explicit_marking() {
    for (name, text, explicit, expected) in [
        (COOKIE, "1234567890123456789", false, true),
        (COOKIE, "12345678901234567890", false, false),
        (AUTHORIZATION, "Bearer example", false, true),
        (HeaderName::from_static("extra"), "value", true, true),
    ] {
        let mut value = HeaderValue::from_static(text);
        mark(&name, &mut value, explicit);
        assert_eq!(value.is_sensitive(), expected);
    }
}
