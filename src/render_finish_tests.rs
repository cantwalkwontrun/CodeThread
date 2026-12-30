use super::*;
use crate::finish::{Diagram, LOOKS, Pin};

fn add_pin(s: &mut Scene) {
    s.finish.labels.enabled = true;
    s.finish.labels.source = s.workflow.fingerprint;
    s.finish.labels.pins.push(Pin {
        side: 0,
        offset: 0.,
        module: 0,
        function: None,
        caption: "render".into(),
        detail: "draw.rs".into(),
    });
}

#[test]
fn overlay_linear_and_straight_alpha() {
    let mut s = Scene {
        width: 320,
        height: 180,
        ..Default::default()
    };
    add_pin(&mut s);
    let l = &mut s.finish.labels;
    l.layout = 3;
    l.marker = 1;
    l.radius = 16.;
    l.accent = [255, 128, 0];
    let d = Diagram::new(&s, vec![(0, [160., 90.])], 0.);
    let mut rgba = vec![0; 320 * 4];
    let mut png = vec![0; 320 * 8];
    let mut exr = vec![0; 320 * 8];
    for (data, bpp, hdr) in [
        (&mut rgba, 4, false),
        (&mut png, 8, false),
        (&mut exr, 8, true),
    ] {
        d.blend(&s.finish.labels, data, [90, 1], bpp, hdr, None)
            .unwrap();
        assert_eq!(data[0], 0);
    }
    let i = 160;
    assert_eq!(&rgba[i * 4..i * 4 + 4], &[255, 128, 0, 255]);
    let read_png = |c: usize| u16::from_be_bytes(png.as_chunks::<2>().0[i * 4 + c]);
    assert_eq!(
        [read_png(0), read_png(1), read_png(2), read_png(3)],
        [65535, 128 * 257, 0, 65535]
    );
    let read_hdr = |c: usize| half::f16::from_le_bytes(exr.as_chunks::<2>().0[i * 4 + c]).to_f32();
    assert_eq!([read_hdr(0), read_hdr(2), read_hdr(3)], [1., 0., 1.]);
    assert!((read_hdr(1) - (128f32 / 255.).powf(2.2)).abs() < 0.001);
    for (i, pixel) in rgba.as_chunks::<4>().0.iter().enumerate() {
        if (1..255).contains(&pixel[3]) {
            let red = half::f16::from_le_bytes(exr.as_chunks::<2>().0[i * 4]).to_f32();
            assert!((red - f32::from(pixel[3]) / 255.).abs() < 0.001);
        }
    }
}

#[test]
fn full_streak_reach_fits_the_smallest_budget() {
    let mut s = Scene {
        width: 32768,
        height: 32768,
        ..Default::default()
    };
    s.finish.fx.enabled = true;
    s.finish.fx.levels[3] = 1.;
    for budget in [192, 193, 224, 256, 320, 512, 640, 4096] {
        s.visual.budget = budget;
        assert_eq!(gutter(&s), 1152);
        for bpp in [4, 8] {
            let (w, h) = tile_shape(&s, bpp);
            assert!(w * h <= s.visual.tile_limit().pow(2));
            assert!(w >= 2 * gutter(&s) + 256 && h >= 640);
            for (extent, tile, pad) in [(s.width, w, gutter(&s)), (s.height, h, 256)] {
                let core = tile - 2 * pad;
                for start in (0..extent).step_by(core as usize) {
                    let origin = tile_origin(start, extent, tile, pad);
                    assert!(origin <= start.saturating_sub(pad));
                    assert!(origin + tile <= extent);
                    assert!(origin + tile >= (start + core + pad).min(extent));
                }
            }
        }
    }
}

#[test]
fn cropped_strands_share_the_same_outer_edges_across_budgets() {
    let _guard = test_adapter();
    let mut r = Renderer::new().unwrap();
    let mut s = Scene {
        width: 1536,
        height: 1344,
        scale: 2.,
        bloom: 0.,
        ..Default::default()
    };
    s.finish.fx.enabled = true;
    s.finish.fx.mix = 1.;
    s.finish.fx.levels.fill(0.);
    s.finish.fx.levels[..7].copy_from_slice(&[0., 0., 1., 1., 0., 0., 0.]);
    let full = r.draw(&s, 15).unwrap();
    s.visual.budget = 192;
    let tiled = r.draw(&s, 15).unwrap();
    let (w, h) = (s.width as usize, s.height as usize);
    for x in [0, w - 64] {
        let mut error = 0u64;
        for y in 0..h {
            let start = 4 * (y * w + x);
            for i in start..start + 4 * 64 {
                error += u64::from(full[i].abs_diff(tiled[i]));
            }
        }
        assert!(error < (h * 64 * 4) as u64, "edge x={x}, error {error}");
    }
}

#[test]
fn every_look_changes_the_frame_and_can_be_removed() {
    let _guard = test_adapter();
    let mut r = Renderer::new().unwrap();
    let mut s = Scene {
        width: 1920,
        height: 1080,
        ..Default::default()
    };
    let frame = 116;
    let clean = r.draw(&s, frame).unwrap();
    let save = |name: &str, data: &[u8]| {
        if let Some(dir) = std::env::var_os("CODETHREAD_TEST_IMAGES") {
            image::save_buffer(
                std::path::PathBuf::from(dir).join(format!("{name}.png")),
                data,
                1920,
                1080,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
    };
    save("Clean", &clean);
    for (i, (name, _)) in LOOKS.iter().enumerate() {
        s.finish.fx.set_weight(i, 1.);
        let shot = r.draw(&s, frame).unwrap();
        let changed = |a: &[u8], b: &[u8]| {
            a.as_chunks::<4>()
                .0
                .iter()
                .zip(b.as_chunks::<4>().0.iter())
                .filter(|(x, y)| x[..3].iter().zip(&y[..3]).any(|(c, d)| c.abs_diff(*d) >= 8))
                .count()
        };
        let pixels = changed(&clean, &shot);
        println!("{name} {pixels} changed pixels");
        assert!(pixels > 100, "{name}");
        if *name == "Prism" {
            save("Prism", &shot);
            let mut no_sep = s.clone();
            no_sep.finish.fx.set_level(2, 0.);
            let delta = changed(&shot, &r.draw(&no_sep, frame).unwrap());
            println!("Prism RGB separation alone {delta} changed pixels");
            assert!(delta > 100);
        }
        s.finish.fx.set_weight(i, 0.);
        assert!(r.draw(&s, frame).unwrap() == clean, "{name} did not clear");
    }
}
#[test]
fn tiled_effects_match_and_loop() {
    let _guard = test_adapter();
    let mut r = Renderer::new().unwrap();
    let mut s = Scene {
        width: 480,
        height: 270,
        ..Default::default()
    };
    crate::live::apply(
        &mut s,
        crate::activity::from_buffer("fn render() {}", "draw.rs").unwrap(),
    );
    add_pin(&mut s);
    s.visual.auto_frame = true;
    s.finish.fx.enabled = true;
    s.finish.labels.pulse = true;
    s.finish.fx.levels.fill(0.);
    let clean = r.draw(&s, 0).unwrap();
    for (i, name) in crate::finish::CONTROLS.iter().enumerate() {
        s.finish.fx.levels[i] = 1.;
        assert!(r.draw(&s, 0).unwrap() != clean, "{name} had no effect");
        s.finish.fx.levels[i] = 0.;
    }
    for (name, levels) in LOOKS {
        s.finish.fx.levels = levels;
        assert!(
            r.draw(&s, 0).unwrap() == r.draw(&s, s.count()).unwrap(),
            "{name}"
        );
    }
    s.width = 1792;
    s.height = 1024;
    s.visual.budget = 1024;
    s.finish.fx.levels = [0.6; 15];
    s.visual.shutter = 180.;
    s.visual.temporal = 2;
    s.visual.spatial = 1;
    assert!(s.visual.tile_limit() >= s.width);
    let full = r.draw(&s, 15).unwrap();
    s.visual.budget = 192;
    assert!(s.visual.tile_limit() < s.width);
    let tiled = r.draw(&s, 15).unwrap();
    assert_eq!(tiled.len(), full.len());
    let error = full
        .iter()
        .zip(&tiled)
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum::<u64>();
    assert!(
        error < full.len() as u64,
        "mean error exceeded one channel step"
    );
    s.width = 15360;
    s.height = 8640;
    s.visual.budget = 1024;
    assert_eq!(gutter(&s), 512);
}

#[test]
#[ignore = "manual 8K labelled frame benchmark"]
fn labelled_benchmark() {
    let _lock = crate::gpu::test_adapter();
    let mut r = Renderer::new().unwrap();
    let mut scene = Scene {
        width: 7680,
        height: 4320,
        ..Default::default()
    };
    crate::live::apply(
        &mut scene,
        crate::activity::from_buffer("fn render() {}", "draw.rs").unwrap(),
    );
    for n in [0, 1, 8] {
        while scene.finish.labels.pins.len() < n {
            add_pin(&mut scene);
        }
        let mut timings = vec![];
        for frame in 0..4 {
            let t = std::time::Instant::now();
            r.stream(&scene, frame, &mut std::io::sink(), &AtomicBool::new(false))
                .unwrap();
            if frame > 0 {
                timings.push(t.elapsed().as_secs_f64() * 1000.);
            }
        }
        timings.sort_by(f64::total_cmp);
        println!("8K {n} labels median {:.1} ms", timings[1]);
    }
}

#[test]
#[ignore = "manual monitor and lens output matrix through 16K"]
fn effects_resolution_matrix() {
    #[derive(Default)]
    struct Measure {
        bytes: usize,
        lit: usize,
    }
    impl std::io::Write for Measure {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.bytes += bytes.len();
            self.lit += bytes
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|px| px[1] > 48)
                .count();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let _guard = test_adapter();
    let mut r = Renderer::new().unwrap();
    let mut scene = Scene::default();
    scene.finish.fx.enabled = true;
    scene.finish.fx.levels = [0.65; 15];
    scene.finish.fx.mix = 0.;
    scene.animation.tracks = std::sync::Arc::new(vec![crate::animate::Track {
        channel: 144,
        ease: Default::default(),
        keys: vec![[0., 1.], [0.5, 0.]],
    }]);
    scene.width = 480;
    scene.height = 270;
    let animated = r.draw(&scene, 0).unwrap();
    scene.animation.tracks = Default::default();
    assert!(animated != r.draw(&scene, 0).unwrap());
    scene.finish.fx.mix = 1.;
    assert!(animated == r.draw(&scene, 0).unwrap());
    for height in [270, 540, 1080, 2160, 4320, 8640] {
        scene.width = height * 16 / 9;
        scene.height = height;
        let mut out = Measure::default();
        r.stream(&scene, 0, &mut out, &AtomicBool::new(false))
            .unwrap();
        let pixels = (scene.width * scene.height) as usize;
        assert_eq!(out.bytes, pixels * 4);
        let fraction = out.lit as f64 / pixels as f64;
        assert!((0.001..0.90).contains(&fraction));
        println!(
            "{}x{height} · {} bytes · {:.2}% lit",
            scene.width,
            out.bytes,
            fraction * 100.
        );
    }
}

#[test]
fn proof_matches_output_and_grain_holds_across_frames() {
    let _lock = crate::gpu::test_adapter();
    let mut r = Renderer::new().unwrap();
    let mut s = Scene {
        width: 2048,
        height: 1440,
        bloom: 0.,
        ..Default::default()
    };
    s.visual.budget = 192;
    s.finish.fx.enabled = true;
    s.finish.fx.levels.fill(0.);
    s.finish.fx.levels[..7].copy_from_slice(&[0., 0., 0., 0., 0., 1., 0.]);
    s.finish.fx.grain_hold = 2;
    let cancel = AtomicBool::new(false);
    assert!(work_estimate(&s).contains("4 tiles"));
    crate::live::apply(
        &mut s,
        crate::activity::from_buffer("fn draw() {}", "draw.rs").unwrap(),
    );
    add_pin(&mut s);
    for halation in [0., 0.5] {
        s.finish.fx.levels[4] = halation;
        s.finish.fx.levels[7..].fill(halation);
        let full = r.draw(&s, 3).unwrap();
        for [x, y] in [[0, 0], [900, 700], [1520, 1100]] {
            let region = r.proof(&s, 3, &cancel, [x, y, 512, 320]).unwrap();
            let expected = (y..y + 320)
                .flat_map(|row| {
                    let start = ((row * s.width + x) * 4) as usize;
                    full[start..start + 512 * 4].iter().copied()
                })
                .collect::<Vec<_>>();
            assert_eq!(region.len(), expected.len());
            assert!(region == expected);
        }
    }
    let image = r.draw(&s, 1).unwrap();
    s.finish.fx.grain_hold = 1;
    assert!(image != r.draw(&s, 1).unwrap());
    assert!(r.draw(&s, 0).unwrap() == r.draw(&s, s.count()).unwrap());

    s.width = 480;
    s.height = 270;
    s.fps = 1000;
    s.speed = 0.125;
    s.seconds = 3600;
    s.finish.fx.levels[4] = 0.;
    let late = r.draw(&s, 1 << 24).unwrap();
    assert!(late != r.draw(&s, (1 << 24) + 1).unwrap());
    assert_eq!(s.count(), 28_800_000);
}

#[test]
fn direct_composite_matches_negligible_bloom() {
    let _lock = crate::gpu::test_adapter();
    let mut r = Renderer::new().unwrap();
    let mut s = Scene {
        width: 480,
        height: 270,
        ..Default::default()
    };
    for enabled in [false, true] {
        s.finish.fx.enabled = enabled;
        s.finish.fx.levels.fill(0.);
        s.finish.fx.levels[..7].copy_from_slice(&[0.5, 0., 0., 0., 0., 0., 0.]);
        s.bloom = 0.;
        let direct = r.draw(&s, 5).unwrap();
        s.bloom = 1e-20;
        assert!(direct == r.draw(&s, 5).unwrap());
    }
}

#[test]
fn compact_proof_readback_reuses_textures_and_keeps_label_grid() {
    let _guard = test_adapter();
    let mut r = Renderer::new().unwrap();
    let mut s = Scene {
        width: 1536,
        height: 1152,
        ..Default::default()
    };
    crate::live::apply(
        &mut s,
        crate::activity::from_buffer("fn draw() {}", "draw.rs").unwrap(),
    );
    add_pin(&mut s);
    s.finish.fx.set_weight(5, 1.);
    let cancel = AtomicBool::new(false);
    for budget in [192, 1024] {
        s.visual.budget = budget;
        let full = r.draw(&s, 3).unwrap();
        let (tw, th) = tile_shape(&s, 4);
        let w = if tw < s.width { tw - gutter(&s) } else { tw };
        let h = if th < s.height { th - 512 } else { th };
        assert_eq!(
            r.targets.as_ref().unwrap().read.size(),
            transfer(w, h, Output::Standard).1
        );
        for [x, y, w, h] in [[511, 501, 281, 311], [1535, 1151, 1, 1], [45, 36, 512, 320]] {
            let crop = r.proof(&s, 3, &cancel, [x, y, w, h]).unwrap();
            assert_eq!(
                r.targets.as_ref().unwrap().read.size(),
                transfer(w, h, Output::Standard).1
            );
            assert_eq!(crop.len(), (w * h * 4) as usize);
            for row in 0..h {
                let offset = (((y + row) * s.width + x) * 4) as usize;
                let from = (row * w * 4) as usize;
                let len = (w * 4) as usize;
                assert!(crop[from..from + len] == full[offset..offset + len]);
            }
        }
        assert!(full == r.draw(&s, 3).unwrap());
    }
}

#[test]
fn unaligned_tile_boundaries_preserve_bloom_grid() {
    let _guard = test_adapter();
    let mut renderer = Renderer::new().unwrap();
    let mut scene = Scene {
        width: 1798,
        height: 1452,
        bloom: 1.5,
        ..Default::default()
    };
    for auto in [false, true] {
        scene.visual.auto_frame = auto;
        scene.visual.budget = 1024;
        let full = renderer.draw(&scene, 13).unwrap();
        scene.visual.budget = 192;
        let (w, h) = tile_shape(&scene, 4);
        assert!(w < scene.width && h < scene.height);
        let tiled = renderer.draw(&scene, 13).unwrap();
        assert_eq!(tiled.len(), full.len());
        let mut error = 0u64;
        let mut count = 0;
        for (idx, (a, b)) in full.iter().zip(&tiled).enumerate() {
            let px = idx as u32 / 4;
            if (px % scene.width).abs_diff(w - gutter(&scene)) <= 16
                || (px / scene.width).abs_diff(h - 512) <= 16
            {
                error += u64::from(a.abs_diff(*b));
                count += 1;
            }
        }
        eprintln!("Seam error {error} over {count} channels");
        assert!(error < count, "seam drift {error} over {count} channels");
    }
}
