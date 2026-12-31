use leak::{Event, KeyCode, MAX_PASTE, Parser};

fn feed(parser: &mut Parser, input: &[u8]) -> Vec<Event> {
    parser.feed(input);
    std::iter::from_fn(|| parser.next_event()).collect()
}

#[test]
fn oversized_sequences_are_discarded() {
    let ends: [(&[u8], &[u8]); 5] = [
        (b"\x1b[", b"A"),
        (b"\x1b]", b"\x07"),
        (b"\x1b]", b"\x1b\\"),
        (b"\x1bP", b"\x1b\\"),
        (b"\x1b_", b"\x1b\\"),
    ];
    for (start, end) in ends {
        let mut parser = Parser::new();
        assert_eq!(feed(&mut parser, start), []);
        for _ in 0..100 {
            assert_eq!(feed(&mut parser, &[b'1'; 1024]), []);
        }
        let after = feed(&mut parser, &[end, b"x"].concat());
        assert_eq!(after, [Event::Key(KeyCode::Char('x').into())], "{start:?}");
    }
}

#[test]
fn oversized_paste_is_truncated() {
    let mut parser = Parser::new();
    feed(&mut parser, b"\x1b[200~");
    let chunk = vec![b'a'; 1 << 20];
    for _ in 0..=MAX_PASTE >> 20 {
        assert_eq!(feed(&mut parser, &chunk), []);
    }
    match &feed(&mut parser, b"\x1b[201~\x1b[200~b\x1b[201~")[..] {
        [Event::Paste(cut), Event::Paste(next)] => {
            assert!(cut.truncated && cut.text.len() == MAX_PASTE);
            assert!(!next.truncated && next.text == "b");
        }
        other => panic!("{} events", other.len()),
    }
}
