use super::*;

#[test]
fn a_script_reads_one_step_a_line_or_steps_between_semicolons() {
    let steps = parse(
        "# a comment; not a step\nwait 0.5\nmove #play 0.4; move 10 20\nclick\nclick #save\ndrag 5 6 1\n\
         type \"Hi; there\" 0.05\nkey Ctrl+A\nscroll -120\nleave\nclick \"Post  quest\":2 0.5\nresize 200 100\nresize 50.5 60 2",
    )
    .unwrap();
    assert_eq!(
        steps,
        [
            Step::Wait(0.5),
            Step::Move(Target::Element("play".into()), 0.4),
            Step::Move(Target::Point(10.0, 20.0), GLIDE),
            Step::Click(None, 0.0),
            Step::Click(Some(Target::Element("save".into())), GLIDE),
            Step::Drag(Target::Point(5.0, 6.0), 1.0),
            Step::Type("Hi; there".into(), 0.05),
            Step::Key("Ctrl+A".into()),
            Step::Scroll(-120.0, SCROLL),
            Step::Leave,
            Step::Click(Some(Target::Text("Post  quest".into(), 2)), 0.5),
            Step::Resize(200.0, 100.0, RESIZE),
            Step::Resize(50.5, 60.0, 2.0),
        ]
    );
    for bad in [
        "jump 1",
        "move",
        "wait x",
        "type \"open",
        "wait -1",
        "click \"Go\":0",
        "move \"Go\":x",
        "resize 0 10",
        "resize 10",
        "resize 10 x",
    ] {
        assert!(parse(bad).is_err(), "`{bad}` should be refused");
    }
}

#[test]
fn keys_have_their_dom_values_codes_and_modifiers() {
    let (k, code, mods) = key("Ctrl+Shift+a");
    assert_eq!((k.as_str(), code.as_str()), ("A", "KeyA"));
    assert!(mods.ctrl && mods.shift && !mods.alt);
    let (k, code, mods) = key("Enter");
    assert_eq!((k.as_str(), code.as_str(), mods), ("Enter", "Enter", Modifiers::NONE));
}

/// Records a page with a button that changes when hovered and a field, and reads the clip back.
#[test]
fn a_recording_hovers_clicks_and_types_as_a_user_would() {
    hover_click_and_type(Encoder::Builtin);
}

#[test]
fn ffmpeg_writes_the_same_clip_when_it_is_installed() {
    if ffmpeg::available() {
        hover_click_and_type(Encoder::Ffmpeg);
    }
}

fn hover_click_and_type(encoder: Encoder) {
    let dir = std::env::temp_dir().join(format!("sprig-record-{}-{encoder:?}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let page = dir.join("page.html");
    std::fs::write(
        &page,
        r#"<style>body{margin:0;background:#fff}
button{position:absolute;left:20px;top:20px;width:100px;height:40px;border:none;background:#0a0;transition:none}
button:hover{background:#00f}
input{position:absolute;left:20px;top:100px;width:200px}</style>
<button id="b">Go</button><input id="f">"#,
    )
    .unwrap();
    let out = dir.join("clip.webp");
    let options = Options {
        page: page.clone(),
        out: Some(out.clone()),
        viewport: crate::parse_size("300x160").unwrap(),
        scale: 1.0,
        fps: 20,
        seconds: None,
        script: "move #b 0.2; wait 0.2; click #f 0.2; type \"hey\" 0.05; leave".into(),
        quality: webp::Quality::Lossless,
        cursor: true,
        system_fonts: false,
        on_screen_keyboard: false,
        gpu: false,
        encoder,
    };
    run(&options).unwrap();
    let file = std::fs::read(&out).unwrap();
    let mut decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(&file)).unwrap();
    assert_eq!(decoder.dimensions(), (300, 160));
    let mut buf = vec![0; decoder.output_buffer_size().unwrap()];
    let channels = buf.len() / (300 * 160);
    let pixel = |buf: &[u8], x: usize, y: usize| buf[(y * 300 + x) * channels..][..3].to_vec();
    let (mut hovered, mut was_green) = (false, false);
    let mut ms = 0;
    while let Ok(d) = decoder.read_frame(&mut buf) {
        ms += d;
        let p = pixel(&buf, 30, 25);
        was_green |= p == [0, 170, 0];
        hovered |= p == [0, 0, 255];
    }
    assert!(was_green && hovered, "the button shows, then hovered");
    // The script (0.87 s with the click's hold) and the 0.8 s tail after it.
    assert!((1600..1750).contains(&ms), "{ms} ms");
    // Typed text ends up in the field: some ink in it at the end.
    let ink = (24..120).any(|x| (104..120).any(|y| pixel(&buf, x, y).iter().all(|&c| c < 120)));
    assert!(ink, "typed text in the field");
    // A step aimed at an element that isn't there says so.
    let missing = Options {
        script: "move #nowhere".into(),
        ..options
    };
    assert!(run(&missing).unwrap_err().contains("nowhere"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_click_presses_where_its_glide_ends() {
    let mut doc = Document::from_html(
        "page.html",
        "<style>body{margin:0}button{position:absolute;left:10px;top:4px;width:40px;height:16px}</style>\
         <button id=\"b\">File</button>",
    );
    doc.set_event_log(true);
    let vp = crate::parse_size("300x200").unwrap();
    doc.update(vp);
    let mut player = Player::new(parse("wait 0.2; click #b 0.3; wait 0.3").unwrap(), vp);
    let mut presses = Vec::new();
    for i in 0..30 {
        let t = f64::from(i) / 30.0;
        doc.set_time(t);
        player.advance(&mut doc, t).unwrap();
        presses.extend(doc.events().iter().filter_map(|e| match e.kind {
            sprig::EventKind::Press { x, y } => Some((x, y)),
            _ => None,
        }));
        doc.update(vp);
    }
    assert_eq!(presses, [(30.0, 12.0)], "pressed once, where it arrived");
}

#[test]
fn text_on_the_page_is_a_target() {
    let mut doc = Document::from_html(
        "page.html",
        "<style>body{margin:0}p{margin:0;height:20px;width:100px}</style>\
         <p>Go</p><p style=\"display:none\">Go</p><p>Stay</p><p>  Go  </p>",
    );
    let vp = crate::parse_size("300x200").unwrap();
    doc.update(vp);
    let player = Player::new(Vec::new(), vp);
    let at = |t: Target| player.resolve(&doc, &t);
    assert_eq!(at(Target::Text("Go".into(), 1)), Ok((50.0, 10.0)));
    // What isn't drawn doesn't count, and spaces are collapsed.
    assert_eq!(at(Target::Text("Go".into(), 2)), Ok((50.0, 50.0)));
    assert!(at(Target::Text("Go".into(), 3)).unwrap_err().contains("fewer than 3"));
    assert!(at(Target::Text("Leave".into(), 1)).unwrap_err().contains("Leave"));
}

/// A page narrowed by `resize` lays out at each size on its way, drawn at the clip's top left over a backdrop
/// with its edge marked.
#[test]
fn a_resized_page_lays_out_again_inside_the_clip() {
    let dir = std::env::temp_dir().join(format!("sprig-record-resize-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let page = dir.join("page.html");
    std::fs::write(
        &page,
        "<style>body{margin:0;background:#fff}div{height:40px;background:#0a0}</style><div></div>",
    )
    .unwrap();
    let frames = dir.join("frames");
    let options = Options {
        page: page.clone(),
        out: Some(frames.clone()),
        viewport: crate::parse_size("200x100").unwrap(),
        scale: 1.0,
        fps: 10,
        seconds: Some(1.0),
        script: "resize 100 50 0.5".into(),
        quality: webp::Quality::Lossless,
        cursor: false,
        system_fonts: false,
        on_screen_keyboard: false,
        gpu: false,
        encoder: Encoder::Builtin,
    };
    run(&options).unwrap();
    let last = png::Decoder::new(std::io::BufReader::new(
        std::fs::File::open(frames.join("00009.png")).unwrap(),
    ));
    let mut reader = last.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut buf).unwrap();
    let px = |x: usize, y: usize| buf[(y * 200 + x) * 4..][..3].to_vec();
    assert_eq!(px(50, 20), [0, 170, 0], "the div, as wide as the page");
    assert_eq!(px(50, 45), [255, 255, 255], "the page under it");
    assert_eq!(px(101, 20), EDGE[..3], "the page's edge");
    assert_eq!(px(150, 20), BACKDROP[..3], "beside the page");
    assert_eq!(px(50, 80), BACKDROP[..3], "under the page");
    let too_big = Options {
        script: "resize 300 50".into(),
        ..options
    };
    assert!(run(&too_big).unwrap_err().contains("bigger than the clip"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// `key Ctrl+Shift+W` opens the inspector over the page as `sprig view` does: steps aim into its panel first,
/// a click on Pick then on the page selects what's under the pointer, and Escape closes it.
#[cfg(feature = "inspector")]
#[test]
fn the_inspector_opens_over_the_page_and_steps_aim_into_it() {
    let mut doc = Document::from_html(
        "page.html",
        "<style>body{margin:0}p{margin:0;height:20px;width:100px}</style><p id=\"go\">Go</p>",
    );
    let vp = crate::parse_size("900x600").unwrap();
    doc.update(vp);
    let steps = parse("key Ctrl+Shift+W; wait 0.1; click #go; wait 0.1; key Escape").unwrap();
    let mut player = Player::new(steps, vp);
    let mut t = 0.0;
    let mut opened = false;
    let mut picked = false;
    while t < 3.0 {
        player.advance(&mut doc, t).unwrap();
        doc.update(vp);
        if let Some(panel) = player.inspect.update(&doc, true, vp) {
            opened = true;
            let tree = panel.tree();
            picked |= tree.descendants(tree.root()).any(|n| {
                tree.get(n)
                    .and_then(|n| n.text())
                    .is_some_and(|s| s.contains("Authored at page.html"))
            });
        }
        t += 0.05;
    }
    assert!(opened, "the panel opened");
    assert!(
        picked,
        "the inspector opens picking, and a click on the paragraph picked it"
    );
    assert!(player.inspect.document().is_none(), "Escape closed it");
}
