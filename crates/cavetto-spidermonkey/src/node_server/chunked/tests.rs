use super::*;
use std::future::poll_fn;
use tokio::io::AsyncReadExt;

#[test]
fn fragmented_upload_preserves_only_verified_fields() {
    let first = b"POST / HTTP/1.1\r\ntRansfer-Encoding: chunked\r\n\r\n";
    let mut headers = HeaderMap::new();
    headers.insert(
        "transfer-encoding",
        "chunked".parse().expect("transfer coding"),
    );
    let tail=b"5;note=body\r\n0\r\n\r\n\r\n0\r\nX-Tag: a\r\nx-tag: b\r\n\r\nGET /next HTTP/1.1\r\nx-NEXT: ok\r\n\r\n";
    for split in 0..=tail.len() {
        let mut capture = Capture::default();
        capture.feed(first);
        capture.feed(&tail[..split]);
        let req = capture.request(&headers, false).expect("first message");
        capture.feed(&tail[split..]);
        let mut trailers = HeaderMap::new();
        trailers.append("x-tag", "a".parse().expect("field"));
        assert!(req.trailers(&trailers).is_none());
        trailers.append("x-tag", "b".parse().expect("field"));
        assert_eq!(
            req.trailers(&trailers).expect("trailers"),
            ["X-Tag", "a", "x-tag", "b"]
        );
        let mut next = HeaderMap::new();
        next.insert("x-next", "ok".parse().expect("field"));
        assert_eq!(
            capture
                .request(&next, false)
                .and_then(|r| r.headers)
                .expect("next message"),
            ["x-NEXT", "ok"]
        );
    }
}

#[tokio::test]
async fn short_writes_do_not_interpret_chunk_data_as_the_terminator() {
    let head = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n";
    let body = b"5\r\n0\r\n\r\n\r\n0\r\n\r\n";
    let fields = b"x-Test: one\r\nX-tEst: two\r\n";
    let bytes = [head.as_slice(), body].concat();
    let expected = [head.as_slice(), &body[..body.len() - 2], fields, b"\r\n"].concat();
    for split in 1..=bytes.len() {
        let (mut left, mut right) = tokio::io::duplex(2);
        let mut out = Output::default();
        let line = Fields::default();
        out.begin(head, Some(line.clone()));
        let write = async {
            let mut consumed = 0;
            for chunk in bytes.chunks(split) {
                let mut src = chunk;
                if consumed + src.len() > bytes.len() - 5 && consumed <= bytes.len() - 5 {
                    line.lock().expect("trailer lock").extend_from_slice(fields);
                }
                while !src.is_empty() {
                    let n = poll_fn(|cx| out.write(&mut left, cx, src))
                        .await
                        .expect("write");
                    assert!(n > 0);
                    src = &src[n..];
                    consumed += n;
                }
            }
            poll_fn(|cx| out.drain(&mut left, cx)).await.expect("flush");
            drop(left);
        };
        let mut read = Vec::new();
        let (_, result) = tokio::join!(write, right.read_to_end(&mut read));
        result.expect("read");
        assert_eq!(read, expected);
    }
}

#[test]
fn relaxed_values_survive_fragmentation_without_changing_the_body() {
    let request = b"POST / HTTP/1.1\r\nX-Note: a\x01b\r\nContent-Length: 3\r\n\r\na\x01b";
    for split in 0..request.len() {
        let mut data = request.to_vec();
        let mut capture = Capture::default();
        capture.read(&mut data[..split], true);
        capture.read(&mut data[split..], true);
        assert!(data.ends_with(b"\r\n\r\na\x01b"));
        let mut fields = HeaderMap::new();
        fields.insert("x-note", "a?b".parse().expect("field"));
        fields.insert("content-length", "3".parse().expect("length"));
        let raw = capture
            .request(&fields, true)
            .and_then(|r| r.headers)
            .expect("head");
        assert_eq!(raw[1], "a\x01b");
    }
    for line in ["Host: a\x01b", "Content-Length: 3\x7f", "X-Note: a\0b"] {
        let header = format!("GET / HTTP/1.1\r\n{line}\r\n\r\n");
        assert!(super::super::validation::mask(header.as_bytes()).is_none());
    }
}
