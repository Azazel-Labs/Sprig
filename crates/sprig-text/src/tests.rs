use super::*;

fn run(e: &mut TextEngine, text: &str, size: f32) -> Vec<TextRun> {
    let f = e.choose(&[Arc::from("sans-serif")], 400, false).font;
    vec![TextRun {
        range: 0..text.len(),
        font: f,
        size,
        style: 0,
        letter_spacing: 0.0,
        inline_box: None,
        vertical_align: VerticalAlign::default(),
        edges: [0.0; 2],
    }]
}

fn unwrapped() -> ParagraphParams {
    ParagraphParams {
        width: None,
        wrap: false,
        break_words: BreakWords::Overflowing,
        align: TextAlign::Start,
        line_height: None,
    }
}

#[test]
fn lays_out_and_wraps() {
    let mut e = TextEngine::new();
    let text = "Hello wide world";
    let runs = run(&mut e, text, 16.0);
    let one = e.layout(text, &runs, &unwrapped());
    assert_eq!(one.lines.len(), 1);
    assert!(
        one.content_width > 80.0 && one.content_width < 160.0,
        "{}",
        one.content_width
    );
    let narrow = ParagraphParams {
        width: Some(one.content_width * 0.6),
        wrap: true,
        break_words: BreakWords::Overflowing,
        align: TextAlign::Start,
        line_height: Some(20.0),
    };
    let two = e.layout(text, &runs, &narrow);
    assert!(two.lines.len() >= 2);
    assert!(
        (two.height - 20.0 * two.lines.len() as f32).abs() < 0.01,
        "{}",
        two.height
    );
    let min = e.min_content_width(text, &runs, None);
    assert!(min < one.content_width && min > 20.0);
}

#[test]
fn explicit_line_heights_allow_negative_leading() {
    let mut e = TextEngine::new();
    for text in [
        "Hello",
        "Héllo",
        "Hello world again and again",
        "Héllo wörld again and again",
        "One\ntwo\nthree",
    ] {
        let runs = run(&mut e, text, 24.0);
        // Warm the font and exercise the ASCII shortcut on the following layouts too.
        e.layout(text, &runs, &unwrapped());
        let (ascent, descent, _) = e.metrics(runs[0].font);
        for height in [0.0, 8.0, 16.0, 28.8] {
            for width in [None, Some(85.0)] {
                let params = ParagraphParams {
                    width,
                    wrap: width.is_some(),
                    line_height: Some(height),
                    ..unwrapped()
                };
                let p = e.layout(text, &runs, &params);
                for (i, line) in p.lines.iter().enumerate() {
                    assert!(
                        (line.height - height).abs() < 0.001,
                        "{text:?}: {} != {height}",
                        line.height
                    );
                    assert!((line.top - i as f32 * height).abs() < 0.001);
                    let baseline = 0.5 * (height - (ascent + descent) * 24.0) + ascent * 24.0;
                    assert!((line.baseline - line.top - baseline).abs() < 0.001);
                }
                assert!((p.height - p.lines.len() as f32 * height).abs() < 0.001);
            }
        }
    }
}

/// A paragraph said to be in one font, size and style is, however it was laid out.
#[test]
fn paragraphs_said_to_be_one_style_are() {
    let mut e = TextEngine::new();
    let texts = ["12.34", "Hello wide world", "Two\nlines", "caf\u{e9} na\u{ef}ve", ""];
    let mut said = 0;
    // Twice: the built-in font is made the first time the general way lays out with it.
    for text in texts.iter().chain(&texts) {
        let runs = run(&mut e, text, 16.0);
        let mut two = run(&mut e, text, 16.0);
        two.extend(run(&mut e, text, 20.0));
        let half = text.len() / 2;
        (two[0].range, two[1].range) = (0..half, half..text.len());
        for (runs, width) in [(&runs, None), (&runs, Some(40.0)), (&two, None)] {
            let params = ParagraphParams { width, ..unwrapped() };
            for p in [e.layout(text, runs, &params), e.layout_uncached(text, runs, &params).0] {
                if p.one_style && !text.is_empty() {
                    said += 1;
                    let first = &p.glyphs[0];
                    assert!(
                        p.glyphs
                            .iter()
                            .all(|g| (g.font, g.size, g.style) == (first.font, first.size, first.style)),
                        "{text:?}"
                    );
                }
            }
        }
    }
    assert!(said > 0, "plain ASCII on one line is one style");
}

/// Text set at its min-content width breaks between words only, and no word breaks; set any narrower, one
/// does.
#[test]
fn min_content_is_the_narrowest_without_breaking_words() {
    let texts = [
        "Hello wide world",
        "Short",
        "Two\nparagraphs here",
        "AVATAR Toyota WAVE Yo, To. Te Tr",
        "Wrapping is a thing that happens to long text",
        "Total: $1,234.56 (12.5%) -> 99 / 100",
        "mixed\tTabs and  doubled  spaces",
        "Zero\u{200b}width\u{200b}spaces\u{200b}break words",
        "\u{5e9}\u{5dc}\u{5d5}\u{5dd}\u{200b}\u{5e2}\u{5d5}\u{5dc}\u{5dd} \u{5d5}\u{5e2}\u{5d5}\u{5d3}",
    ];
    let mut e = TextEngine::new();
    for text in texts {
        let runs = run(&mut e, text, 14.0);
        let min = e.min_content_width(text, &runs, Some(18.0));
        let at = |e: &mut TextEngine, width: f32| {
            let params = ParagraphParams {
                width: Some(width),
                wrap: true,
                break_words: BreakWords::Overflowing,
                align: TextAlign::Start,
                line_height: Some(18.0),
            };
            e.layout(text, &runs, &params)
        };
        // Lines start at the text's start, after a break, or after a space, tab or zero-width space.
        let whole = |p: &Paragraph| {
            p.lines.iter().all(|l| {
                let before = text[..l.range.start].chars().next_back();
                matches!(before, None | Some(' ' | '\t' | '\n' | '\u{200b}'))
            })
        };
        assert!(
            whole(&at(&mut e, min + 1e-3)),
            "{text:?} at its min-content width {min}"
        );
        assert!(!whole(&at(&mut e, min * 0.95)), "{text:?} narrower than {min}");
    }
}

#[test]
fn cached_layouts_match_fresh_ones() {
    let texts = [
        "Hello wide world",
        "Short",
        "Two\nparagraphs here",
        "",
        "Wrapping is a thing that happens to long text",
    ];
    let widths = [None, Some(30.0), Some(60.0), Some(118.5), Some(400.0)];
    let aligns = [TextAlign::Start, TextAlign::Center, TextAlign::End];
    let mut cached = TextEngine::new();
    for text in texts {
        for &width in &widths {
            for &align in &aligns {
                for wrap in [false, true] {
                    let params = ParagraphParams {
                        width,
                        wrap,
                        break_words: BreakWords::Overflowing,
                        align,
                        line_height: Some(18.0),
                    };
                    let runs = run(&mut cached, text, 14.0);
                    let fresh = TextEngine::new().layout_uncached(text, &runs, &params).0;
                    assert_eq!(cached.layout(text, &runs, &params), fresh, "{text:?} {params:?}");
                }
            }
        }
        let runs = run(&mut cached, text, 14.0);
        let want = TextEngine::new().min_content_width(text, &runs, Some(18.0));
        assert_eq!(cached.min_content_width(text, &runs, Some(18.0)), want);
    }
    assert_eq!(cached.shaped.len(), texts.len());
    cached.trim();
    assert_eq!(cached.shaped.len(), texts.len(), "all used since the start");
    let runs = run(&mut cached, "Short", 14.0);
    cached.layout("Short", &runs, &unwrapped());
    cached.trim();
    assert_eq!(
        cached.shaped.len(),
        1,
        "only the paragraph laid out since the last trim"
    );
}

/// A paragraph forgotten gives its wrapped layouts straight back, for the next text that wraps to lay out
/// into once nothing holds them, whichever entry is filled again first.
#[test]
fn forgotten_wrapped_layouts_are_laid_out_into_again() {
    let mut e = TextEngine::new();
    let wrapped = ParagraphParams {
        width: Some(20.0),
        wrap: true,
        break_words: BreakWords::Overflowing,
        align: TextAlign::Start,
        line_height: None,
    };
    // Entries with no wrapped layout, forgotten first, are the first filled again.
    for text in ["Plain", "Plainer"] {
        let runs = run(&mut e, text, 13.0);
        e.measure(text, &runs, &unwrapped());
    }
    for text in ["Plain", "Plainer"] {
        let runs = run(&mut e, text, 13.0);
        e.forget(text, &runs, None);
    }
    let runs = run(&mut e, "Two words", 13.0);
    let (p, _) = e.layout_unaligned("Two words", &runs, &wrapped);
    assert!(p.lines.len() > 1);
    let at = Arc::as_ptr(&p);
    e.forget("Two words", &runs, None);
    drop(p);
    let runs = run(&mut e, "Other words", 13.0);
    let (q, _) = e.layout_unaligned("Other words", &runs, &wrapped);
    assert_eq!(Arc::as_ptr(&q), at);
    assert_eq!(*q, TextEngine::new().layout_uncached("Other words", &runs, &wrapped).0);
}

#[test]
fn refilled_entries_match_fresh_ones() {
    // Live numbers: each pass lays out new text and trims the last pass's, whose entries are filled again,
    // with their paragraphs once nothing holds them.
    let mut e = TextEngine::new();
    let mut held = Vec::new();
    for pass in 0..6 {
        let mut now = Vec::new();
        for k in 0..4 {
            let text = format!("{}.{:02}", pass * 37 + k * 1000, (pass * 13 + k) % 100);
            let runs = run(&mut e, &text, 13.0);
            let (p, align) = e.layout_unaligned(&text, &runs, &unwrapped());
            assert_eq!(align, TextAlign::Start);
            assert_eq!(
                *p,
                TextEngine::new().layout_uncached(&text, &runs, &unwrapped()).0,
                "{text}"
            );
            now.push(p);
        }
        e.trim();
        // The last pass's paragraphs are let go only now, as a layout is replaced after the next one.
        held = now;
    }
    assert_eq!(held.len(), 4);
    assert!(e.spare.len() <= SPARE_KEPT);
}

#[test]
fn chooses_weights_and_italics() {
    let mut e = TextEngine::new();
    let regular = e.choose(&[Arc::from("Inter")], 400, false);
    let bold_italic = e.choose(&[Arc::from("nonexistent"), Arc::from("sans-serif")], 700, true);
    assert_ne!(regular.font, bold_italic.font);
    assert!(!bold_italic.synthetic_italic, "the built-in has a real italic");
    assert_eq!(e.choose(&[Arc::from("inter")], 400, false), regular);

    // A family without an italic face gets a synthetic one.
    e.add_face("upright", INTER.to_vec(), FaceInfo::default()).unwrap();
    let fake = e.choose(&[Arc::from("upright")], 400, true);
    assert!(fake.synthetic_italic);
    assert_ne!(fake.font, regular.font);
}

/// An engine that looks for installed fonts among the built-in fonts' files, copied to a directory, and the
/// name their files give their family.
fn with_inter_installed() -> (TextEngine, String) {
    static FONTS: OnceLock<(system::Fonts, String)> = OnceLock::new();
    let (fonts, name) = FONTS.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("sprig-installed-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Inter.ttf"), INTER).unwrap();
        std::fs::write(dir.join("Inter-Italic.ttf"), INTER_ITALIC).unwrap();
        // Left for the engines to read the files from when they're used.
        let fonts = system::Fonts::scan(std::slice::from_ref(&dir));
        let name = system::describe(&mut &INTER[..])[0].1[0].clone();
        (fonts, name)
    });
    let mut e = TextEngine::new();
    e.installed = Some(fonts);
    (e, name.clone())
}

#[test]
fn finds_installed_families_only_when_asked() {
    let (mut e, name) = with_inter_installed();
    assert_ne!(
        name, "inter",
        "the file's family must differ from the built-in's for this test"
    );
    let builtin = e.choose(&[Arc::from("inter")], 400, false);
    let families = [Arc::from(name.to_uppercase().as_str()), Arc::from("serif")];
    // Off, the family isn't found and `serif` stands for the built-in.
    assert_eq!(e.choose(&families, 400, false), builtin);
    e.set_system_fonts(true);
    let upright = e.choose(&families, 400, false);
    let italic = e.choose(&families, 400, true);
    assert_ne!(upright.font, builtin.font, "the installed face, not the built-in");
    assert!(!italic.synthetic_italic, "the installed italic face");
    assert_ne!(italic.font, upright.font);
    // Text in it lays out with its glyphs.
    let text = "Installed";
    let runs = [TextRun {
        range: 0..text.len(),
        font: upright.font,
        size: 16.0,
        style: 0,
        letter_spacing: 0.0,
        inline_box: None,
        vertical_align: VerticalAlign::default(),
        edges: [0.0; 2],
    }];
    let p = e.layout(text, &runs, &unwrapped());
    assert!(p.glyphs.iter().all(|g| g.font == upright.font && g.glyph != 0));
    // A list with nothing installed falls back to the built-in, and a family added by the host comes first.
    assert_eq!(e.choose(&[Arc::from("no such font")], 400, false), builtin);
    e.add_face(&name, INTER.to_vec(), FaceInfo::default()).unwrap();
    let added = e.choose(&families, 400, false);
    assert_ne!(added.font, upright.font);
    // Off again, installed faces aren't chosen.
    e.set_system_fonts(false);
    assert_eq!(e.choose(&families, 400, false), added);
    assert!(
        e.choose(&families, 400, true).synthetic_italic,
        "the installed italic isn't chosen"
    );
}

/// On the machine's own fonts: characters the built-in lacks come from an installed fallback font, when one
/// has them (CI's Windows and Linux runners have CJK fonts; a machine without any skips the check).
#[test]
fn draws_what_the_built_in_lacks_from_installed_fonts() {
    let mut e = TextEngine::new();
    let text = "Sprig \u{4e2d}\u{6587} \u{2603}";
    let runs = run(&mut e, text, 16.0);
    let off = e.layout(text, &runs, &unwrapped());
    assert!(off.glyphs.iter().any(|g| g.glyph == 0), "the built-in lacks CJK");
    e.set_system_fonts(true);
    let runs = run(&mut e, text, 16.0);
    let on = e.layout(text, &runs, &unwrapped());
    let latin = on.glyphs[0];
    assert_ne!(latin.glyph, 0);
    let han = on.glyphs.iter().find(|g| g.cluster == 6).unwrap();
    if han.glyph == 0 {
        eprintln!("no installed fallback font has U+4E2D; not checked");
        return;
    }
    assert_ne!(han.font, runs[0].font);
    assert_ne!(han.font, e.instance(e.builtin, 400));
    // The fallback's glyph outlines like any other.
    assert!(!e.outline(han.font, han.glyph).is_empty());
}

#[test]
fn outlines_glyphs() {
    let mut e = TextEngine::new();
    let text = "o";
    let runs = run(&mut e, text, 16.0);
    let p = e.layout(text, &runs, &unwrapped());
    let g = p.glyphs[0];
    let o = e.outline(g.font, g.glyph);
    assert_eq!(o.len(), 2, "an o has an outer and an inner contour");
}

/// Glyphs of the engine's fonts, on another thread, outline what the engine outlines: at every weight (a
/// variable font's instances), and for fonts added after they were made, once passed on.
#[test]
fn glyphs_outline_what_the_engine_does() {
    let mut e = TextEngine::new();
    let text = "Wave";
    let runs = run(&mut e, text, 16.0);
    let regular = e.layout(text, &runs, &unwrapped()).glyphs.clone();
    let mut glyphs = e.glyphs();
    let heavy_font = e.instance(e.builtin, 900);
    assert_eq!(
        glyphs.fonts().len(),
        e.glyph_fonts().len() - 1,
        "the new weight isn't among them yet"
    );
    glyphs.add_fonts(&e.glyph_fonts()[glyphs.fonts().len()..]);
    let want: Vec<Outline> = regular
        .iter()
        .flat_map(|g| [e.outline(g.font, g.glyph), e.outline(heavy_font, g.glyph)])
        .collect();
    let got: Vec<Outline> = std::thread::spawn(move || {
        regular
            .iter()
            .flat_map(|g| [glyphs.outline(g.font, g.glyph), glyphs.outline(heavy_font, g.glyph)])
            .collect()
    })
    .join()
    .unwrap();
    assert_eq!(got, want);
    assert_ne!(want[0], want[1], "the weights differ");
}
