//! Look through the same passes as the player. Return a single optical
//! quantity in colour where a photograph cannot distinguish the causes.
use super::*;

fn view(pitch: f64, range: f64) -> Orbit {
    Orbit {
        target: Location::ZERO,
        yaw: 0.,
        pitch,
        range,
        following: false,
        align: false,
        ..Orbit::default()
    }
}

fn chart_style() -> Style {
    Style {
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f {return c;}".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f {return behind_at(uv);}".into(),
        ..Style::natural()
    }
}

/// Show only quantities written by the water shader.
fn water_chart(water: &'static str) -> Style {
    Style {
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {
            return vec3f(0.);
        }"
        .into(),
        water: water.into(),
        ..chart_style()
    }
}

/// The top of the sand can be as wet as it can get with the table a
/// hand's breadth below it. Relief changes the colour, slope and shade
/// of the grains, but cannot sort a uniform layer into wet and dry islands.
#[test]
fn saturated_sand_keeps_one_sheen_across_its_grains() {
    let mut stage = Stage::new();
    let chart = Style {
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {
            return vec3f(m.roughness,m.film,m.porous);
        }"
        .into(),
        ..chart_style()
    };
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .unwrap();
    stage.world = Domain::new_empty(|_: [f64; 2]| Column {
        height: 0.12,
        soil: [0., 3.5, 0., 0.],
        compaction: 0.25,
        moisture: 1.,
        water_level: Some(0.),
        ..Default::default()
    });
    for range in [2.2, 6.] {
        let camera = Orbit {
            target: Location::new(0., 0.12, 0.),
            yaw: 2.15,
            ..view(0.39, range)
        };
        let image = stage.seen(&camera, SIZE, &[]).unwrap();
        let mut rough = Vec::new();
        let mut wet = 0;
        for (_, y, p) in image.enumerate_pixels() {
            if y < SIZE[1] / 3 {
                continue;
            }
            rough.push(p[0]);
            wet += i32::from(p[1] > 25);
        }
        rough.sort_unstable();
        let q = |percent: usize| linear(rough[rough.len() * percent / 100]);
        let (low, high) = (q(5), q(95));
        println!("{range} m: roughness {low:.3}..{high:.3}, {wet} samples of free water");
        assert!(
            wet == 0 && high - low < 0.06 && high < 0.85,
            "{range} m: roughness {low:.3}..{high:.3}, {wet} samples of free water"
        );
    }
}

#[test]
fn dry_triangles_do_not_make_a_second_wet_edge() {
    let mut stage = Stage::new();
    let bed = |x: f64, z: f64| 0.36 * (z + 0.32 * x);
    stage.world = Domain::new_empty(move |[x, z]: [f64; 2]| Column {
        height: bed(x, z),
        water_level: Some(0.),
        soil: [0., 0.8, 0., 0.],
        moisture: 0.24,
        ..Default::default()
    });
    let film = Style {
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {
            return vec3f(m.film,0.,0.);
        }"
        .into(),
        water: "fn style_water(w:Water)->vec3f { return vec3f(0.,behind_at(w.uv).r,1.); }".into(),
        ..chart_style()
    };
    stage.renderer.set_style(&stage.gpu, film, &mut ()).unwrap();
    let (image, lens) = draw_settings(
        &mut stage,
        &view(1.2, 2.),
        SIZE,
        Settings::default(),
        &mut (),
    );
    let mut dry = 0;
    let mut wet = 0;
    let mut double = 0;
    for i in -80..=80 {
        let x = f64::from(i) * 0.01;
        for j in -12..45 {
            let z = f64::from(j) * 0.006 - 0.32 * x;
            let at = Location::new(x, bed(x, z), z).relative_to(stage.mesh.anchor);
            let pos = project_px(lens.view_proj_f64, at.into(), SIZE).unwrap();
            let pixel = image.get_pixel(pos.x as u32, pos.y as u32);
            if bed(x, z) > 0.028 && pixel[0] > 25 {
                dry += 1;
            }
            if pixel[2] > 160 && pixel[1] > 25 && bed(x, z) < -0.005 {
                double += 1;
            }
            if bed(x, z) < -0.01 && pixel[2] > 160 {
                wet += 1;
            }
        }
    }
    assert!(
        wet > 500 && dry < 10 && double < 10,
        "{wet} water samples, {dry} glossy dry samples, {double} film under water"
    );
}

#[test]
fn a_smooth_curve_has_no_steps_at_triangle_edges() {
    // Resolve the same shallow changes in slope as a pressed body panel.
    // The depths to the left and right or above and below should meet
    // closely at this pixel, even across joins between triangles.
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|[x, z]: [f64; 2]| Column {
        height: 0.021 * (x + 1.25 * z).cos(),
        ..Default::default()
    });
    let chart = Style {
        finish: "fn style_finish(uv:vec2f)->vec3f {
            let dx=vec2f(frame.viewport.z,0.);
            let dy=vec2f(0.,frame.viewport.w);
            let centre=behind_depth(uv);
            let lo=vec2f(behind_depth(uv-dx),behind_depth(uv-dy));
            let hi=vec2f(behind_depth(uv+dx),behind_depth(uv+dy));
            let jump=length(hi+lo-2.*centre);
            return vec3f(select(0.,1.,jump>0.08*length(hi-lo)),0.,select(0.,1.,centre>0.));
        }"
        .into(),
        ..chart_style()
    };
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .unwrap();
    let image = stage.seen(&view(0.54, 2.5), SIZE, &[]).unwrap();
    let mut jumps = 0;
    let mut seen = 0;
    for (_, _, p) in image
        .enumerate_pixels()
        .filter(|&(x, y, _)| x > 5 && x < SIZE[0] - 6 && y > 5 && y < SIZE[1] - 6)
    {
        jumps += usize::from(p[0] > 200);
        seen += usize::from(p[2] > 200);
    }
    assert!(seen > 80000 && jumps < 10, "{jumps} steps on {seen} pixels");
}

#[test]
fn a_style_without_relief_keeps_exact_triangle_depth_on_soil() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|[x, z]: [f64; 2]| Column {
        height: 0.021 * (x + 1.25 * z).cos(),
        soil: [0.5, 0.5, 0., 0.],
        ..Default::default()
    });
    let chart = Style {
        ground: "fn style_ground(g:Ground)->Material { return material(vec3f(0.4),1.,0.,g.n); }"
            .into(),
        finish: "fn style_finish(uv:vec2f)->vec3f {
            let dx=vec2f(frame.viewport.z,0.);
            let dy=vec2f(0.,frame.viewport.w);
            let centre=behind_depth(uv);
            let lo=vec2f(behind_depth(uv-dx),behind_depth(uv-dy));
            let hi=vec2f(behind_depth(uv+dx),behind_depth(uv+dy));
            let jump=length(hi+lo-2.*centre);
            return vec3f(select(0.,1.,jump>0.08*length(hi-lo)),0.,select(0.,1.,centre>0.));
        }"
        .into(),
        ..chart_style()
    };
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .expect("relief-free style compiles");
    let image = stage
        .seen(&view(0.54, 2.5), SIZE, &[])
        .expect("relief-free curve renders");
    let mut jumps = 0;
    let mut seen = 0;
    for (_, _, p) in image
        .enumerate_pixels()
        .filter(|&(x, y, _)| x > 5 && x < SIZE[0] - 6 && y > 5 && y < SIZE[1] - 6)
    {
        jumps += usize::from(p[0] > 200);
        seen += usize::from(p[2] > 200);
    }
    assert!(seen > 80000 && jumps < 10, "{jumps} steps on {seen} pixels");
}

fn pool(depth: f64) -> Stage {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(move |_: [f64; 2]| Column {
        height: -depth,
        water_level: Some(0.),
        ..Default::default()
    });
    stage
}

/// Keep the wall visible through clear water against a black floor.
fn marker_style() -> Style {
    Style {
        light:
            "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {return m.albedo;}"
                .into(),
        ground: "fn style_ground(g:Ground)->Material {return material(vec3f(0.),1.,0.,g.n);}"
            .into(),
        ..chart_style()
    }
}

/// A red rectangle across the view at z, from low to high.
fn mark(stage: &Stage, half: f32, [low, high]: [f32; 2], z: f32) -> Solids {
    let verts =
        [(-half, low), (half, low), (half, high), (-half, high)].map(|(x, y)| SolidVertex {
            position: [x, y, z],
            normal: [0., 0., -1.],
            colour: [1., 0., 0.],
            rough: 1.,
            ..Default::default()
        });
    let mut solids = Solids::default();
    let shape = solids.shape(&stage.gpu, &verts, &[0, 1, 2, 0, 2, 3]);
    solids
        .restyle(&stage.renderer.kit(&stage.gpu))
        .expect("solid pipelines");
    solids.show([Part {
        key: 1,
        shape,
        at: Location::ZERO,
        turn: [0., 0., 0., 1.],
    }]);
    solids
}

#[test]
fn a_submerged_mark_appears_once_at_snells_angle() {
    let mut stage = pool(1.2);
    let marker = Style {
        light:
            "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {return m.albedo;}"
                .into(),
        ground: "fn style_ground(g:Ground)->Material {return material(vec3f(0.),1.,0.,g.n);}"
            .into(),
        sky: "fn style_sky(ray:vec3f)->vec3f {return vec3f(0.);}".into(),
        ..chart_style()
    };
    stage
        .renderer
        .set_style(&stage.gpu, marker, &mut ())
        .unwrap();
    let mut solids = mark(&stage, 0.45, [-0.65, -0.4], 0.);
    for pitch in [0.27, 0.42, 0.65] {
        let camera = view(pitch, 4.);
        let (image, lens) =
            draw_settings(&mut stage, &camera, SIZE, Settings::default(), &mut solids);
        // Trace backwards from each end of the mark to the interface,
        // independently of the shader's search in screen space.
        let [_, height, z] = camera.eye().relative_to(Location::ZERO);
        let [top, bottom] = [0.4, 0.65].map(|depth| {
            let (mut lo, mut hi) = (0., -z);
            for _ in 0..40 {
                let d = 0.5 * (lo + hi);
                let air = -z - d;
                if air / air.hypot(height) > 1.333 * d / d.hypot(depth) {
                    lo = d;
                } else {
                    hi = d;
                }
            }
            let hit = Location::new(0., 0., -lo).relative_to(stage.mesh.anchor);
            project_px(lens.view_proj_f64, hit.into(), SIZE).unwrap().y
        });
        let rows: Vec<_> = (0..SIZE[1])
            .filter(|&y| {
                let p = image.get_pixel(SIZE[0] / 2, y);
                p[0] > p[1].saturating_add(70)
            })
            .collect();
        let missed = rows
            .iter()
            .filter(|&&y| f64::from(y) < top - 2. || f64::from(y) > bottom + 2.)
            .count();
        assert!(
            missed <= 1 && rows.len() as f64 >= 0.65 * (bottom - top),
            "pitch {pitch}, expected {top:.1}..{bottom:.1}, saw {rows:?}"
        );
    }
}

/// A tight view makes a single texel span several pixels as on a wide
/// display. A linear interpolation changes its slope abruptly at the
/// centres of texels. Count such kinks in the brightness of the clouds.
fn magnified_clouds(stage: &mut Stage) {
    let mut detail = 0.;
    let mut kinks = 0;
    let mut count = 0;
    for yaw in [0.4, 2.5, 4.6] {
        let camera = Orbit {
            target: Location::new(0., 1., 0.),
            yaw,
            fov: 0.12,
            ..view(0.55, 5.)
        };
        let image = stage.seen(&camera, SIZE, &[]).expect("a picture");
        for y in SIZE[1] / 2 + 5..SIZE[1] - 5 {
            let light = |x| linear(image.get_pixel(x, y)[0]);
            let bend = |x| (light(x - 1) + light(x + 1) - 2. * light(x)).abs();
            for x in 4..SIZE[0] - 4 {
                detail += (light(x + 1) - light(x)).abs();
                kinks += i32::from(bend(x) - bend(x - 1).max(bend(x + 1)) > 0.025);
                count += 1;
            }
        }
    }
    let detail = detail / f64::from(count);
    println!("magnified clouds, detail {detail:.5}, {kinks}/{count} kinks");
    assert!(
        detail > 0.002 && kinks < count / 2000,
        "magnified clouds, detail {detail:.4}, {kinks}/{count} kinks"
    );
}

/// At eye level over a horizontal mirror the sky and its image have
/// opposite elevations. Isolating opacity makes a missed cloud visible
/// even under lighting where it has the same colour as the sky.
#[test]
fn water_and_paint_mirror_the_clouds_overhead() {
    let mut stage = pool(1.);
    let chart = Style {
        sky: "fn style_sky(ray:vec3f)->vec3f {return vec3f(0.);}".into(),
        clouds:"fn style_clouds(ray:vec3f,clear:vec3f,cloud:vec4f)->vec3f {return vec3f(1.-cloud.a);}".into(),
        // Compare the two directions at exactly opposite elevations,
        // with no land, Fresnel term or screen-space object in the way.
        finish:"fn style_finish(uv:vec2f)->vec3f {
            if uv.y<0.5 { return behind_at(uv); }
            let way=normalize(unproject(uv,0.001)-frame.eye.xyz);
            let ray=reflect(way,vec3f(0.,1.,0.));
            let p=frame.eye.xyz-way/way.y;
            return vec3f(sky_mirrored(p,ray).r, sky_smeared(p,ray,0.02).r, sky_smeared(p,ray,0.12).r);
        }".into(),
        ..chart_style()
    };
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .unwrap();
    stage.world.set_weather(0., 15., false);
    let mut error = [0.; 3];
    let mut energy = [0.; 4];
    let mut edge = [0_f64; 2];
    let mut total = 0.;
    let mut count = 0.;
    for yaw in [0.4, 2.5, 4.6] {
        let camera = Orbit {
            target: Location::new(0., 1., 0.),
            yaw,
            ..view(0., 5.)
        };
        let sky = Skylight {
            day: None,
            clouds: stage.world.clouds(),
            pace: 1.,
            blows: vec![],
            changes: None,
            habit: Default::default(),
            look: Default::default(),
            snow: 0.,
            shroud: None,
            eye: camera.eye(),
            time: 0.,
        };
        stage.renderer.follow(&stage.gpu, Some(&sky), true);
        let image = stage.seen(&camera, SIZE, &[]).unwrap();
        for y in 5..SIZE[1] / 2 - 32 {
            let row = |x| {
                let direct = linear(image.get_pixel(x, y)[0]);
                let reflected = image.get_pixel(x, SIZE[1] - y - 1);
                [
                    direct,
                    linear(reflected[0]),
                    linear(reflected[1]),
                    linear(reflected[2]),
                ]
            };
            for x in 4..SIZE[0] - 4 {
                let a = row(x);
                let b = row(x + 3);
                for i in 0..3 {
                    error[i] += (a[i + 1] - a[0]).abs();
                }
                for i in 0..4 {
                    energy[i] += (a[i] - b[i]).abs();
                }
                // At the angular width of wet varnish a cloud spans
                // several pixels. A single sharp step made horizontal
                // bands on trim and vertical cuts in the paint.
                for (axis, (dx, dy)) in [(1_u32, 0_u32), (0, 1)].into_iter().enumerate() {
                    let coat =
                        |k: u32| linear(image.get_pixel(x + k * dx, SIZE[1] - y - 1 + k * dy)[1]);
                    let slope = |k: u32| (coat(k + 1) - coat(k)).abs();
                    edge[axis] = edge[axis].max(slope(1) - slope(0).max(slope(2)));
                }
                total += a[0];
                count += 1.;
            }
        }
    }
    let error = error.map(|x| x / count);
    let energy = energy.map(|x| x / count);
    let cover = total / count;
    println!("cover {cover:.3}, error {error:.3?}, detail {energy:.3?}, edges {edge:.3?}");
    assert!(cover > 0.04 && cover < 0.96 && energy[0] > 0.01);
    assert!(
        edge.into_iter().all(|e| e < 0.06),
        "one-pixel cuts in the paint {edge:.3?}"
    );
    assert!(
        error[0] < 0.06 && error[1] < 0.11,
        "cloud mismatch {error:.3?}"
    );
    assert!(
        energy[1] > 0.55 * energy[0]
            && energy[2] > 0.14 * energy[0]
            && energy[2] < energy[1]
            && energy[3] < 0.6 * energy[2],
        "missing detail or roughness filtering {energy:.3?}"
    );
    magnified_clouds(&mut stage);
    // Move the eye in the time it takes to refresh the sky, across
    // general frame times and a wrap of the first row. Compare the
    // moving image with a full fresh march at the same place.
    let mut camera = Orbit {
        target: Location::new(0., 1., 0.),
        yaw: 0.4,
        ..view(0., 5.)
    };
    let mut pictures = Vec::new();
    for i in 0..=14 {
        let t = f64::from(i) / 60.;
        camera.target = Location::new(12. * t, 1. + t, -4. * t);
        camera.yaw = 0.4 + 0.14 * t;
        let sky = Skylight {
            day: None,
            clouds: stage.world.clouds(),
            pace: 1.,
            blows: vec![],
            changes: None,
            habit: Default::default(),
            look: Default::default(),
            snow: 0.,
            shroud: None,
            eye: camera.eye(),
            time: t,
        };
        stage.time = t;
        stage.renderer.follow(&stage.gpu, Some(&sky), true);
        pictures.push(stage.seen(&camera, SIZE, &[]).unwrap());
    }
    let now = stage.time;
    let (fresh, _) = draw_settings(
        &mut stage,
        &camera,
        SIZE,
        Settings {
            cut: true,
            time: now,
            ..Settings::default()
        },
        &mut (),
    );
    let difference = |a: &image::RgbaImage, b: &image::RgbaImage| {
        let mut sum = 0.;
        let mut count = 0.;
        for y in SIZE[1] / 2 + 32..SIZE[1] - 5 {
            for x in 4..SIZE[0] - 4 {
                sum += (linear(a.get_pixel(x, y)[0]) - linear(b.get_pixel(x, y)[0])).abs();
                count += 1.;
            }
        }
        sum / count
    };
    let errors: Vec<_> = pictures
        .windows(2)
        .map(|pair| difference(&pair[0], &pair[1]))
        .collect();
    let fresh_error = difference(pictures.last().unwrap(), &fresh);
    println!("moving mirror {errors:.4?}, last vs fresh {fresh_error:.4}");
    assert!(
        fresh_error < 0.018 && errors.iter().all(|&v| v > 0.001 && v < 0.055),
        "moving mirror {errors:.4?}, last vs fresh {fresh_error:.4}"
    );
}

#[test]
fn still_water_has_no_unresolved_waves_even_in_a_puddle() {
    let mut stage = Stage::new();
    let chart = water_chart(
        "fn style_water(w:Water)->vec3f {
            let r=water_ripples(w);
            return vec3f(100.*(length(w.n.xz)+length(r.slope)),100.*(r.hidden+w.geo_var),1.);
        }",
    );
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .unwrap();
    for depth in [1.4, 0.006] {
        stage.world = Domain::new_empty(move |_: [f64; 2]| Column {
            height: -depth,
            water_level: Some(0.),
            ..Default::default()
        });
        for range in [3., 100.] {
            let image = stage.seen(&view(0.98, range), SIZE, &[]).unwrap();
            let mut seen = 0;
            let mut bad = 0;
            for p in image.pixels().filter(|p| p[2] > 220) {
                seen += 1;
                bad += usize::from(p[0] > 2 || p[1] > 2);
            }
            assert!(
                seen > 50000 && bad < 10,
                "{depth} m of still water at {range} m, {bad} of {seen} pixels ripple"
            );
        }
    }
}

/// At 55 µm most of the water still sits between pieces of aggregate.
/// A millimetre of free water will flood a dense-graded asphalt surface.
/// Test the fractions with and without a recent shower.
#[test]
fn rain_fills_the_road_texture_before_it_mirrors() {
    let mut stage = pool(0.5);
    let chart = water_chart(
        "fn style_water(w:Water)->vec3f {
            return vec3f(water_stands(w.p,0.000055,w.pixel,0.,1.),
                         water_stands(w.p,0.0005,w.pixel,0.,1.),
                         water_stands(w.p,0.001,w.pixel,0.,1.));
        }",
    );
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .unwrap();
    for spots in [1., 0.] {
        stage.renderer.weather(
            &stage.gpu,
            &oxel_ground::sky::Lately {
                spots,
                ..Default::default()
            },
        );
        let image = stage.seen(&view(0.32, 5.), SIZE, &[]).unwrap();
        let mut peaks = 0;
        let mut full = 0;
        let mut part = 0.;
        let mut n = 0;
        for (x, y, p) in image.enumerate_pixels() {
            if !(30..=450).contains(&x) || !(140..=245).contains(&y) {
                continue;
            }
            n += 1;
            peaks += i32::from(linear(p[0]) > 0.11);
            full += i32::from(linear(p[2]) > 0.95);
            part += linear(p[1]);
        }
        let mid = part / f64::from(n);
        assert!(
            peaks == 0 && full > 99 * n / 100 && (0.2..0.8).contains(&mid),
            "rain {spots}, {peaks} bright patches, half full {mid:.3}, {full}/{n} flooded"
        );
    }
}

/// At a cell boundary the rate of ageing should vary as smoothly
/// as the amount of foam. The first change of map should be continuous.
#[test]
fn foam_fades_across_a_cell_without_a_step() {
    let mut pond = Pond::new();
    let chart = water_chart(
        "fn style_water(w:Water)->vec3f {
            let p=w.uv*vec2f(2.,1.125)+vec2f(-0.5,0.9);
            let fading=abs(foam_since(p,0.).share);
            let step=abs(foam_lies(p,0.499).x-foam_lies(p,0.501).x);
            return vec3f(80.*fading,step,1.);
        }",
    );
    pond.stage
        .renderer
        .set_style(&pond.stage.gpu, chart, &mut ())
        .unwrap();
    let mut foam = oxel_ground::foam::Foam::default();
    // The patch ends at x=0 where the next tile has its own clock.
    let at = Location::ZERO.translated([0.44, 0., 1.5]);
    foam.add(
        at,
        at,
        0.44,
        oxel_ground::systems::Froth {
            foam: 0.45,
            ..Default::default()
        },
    );
    foam.follow(0.11, &|_: Location| [0., 0., 3.]);
    let image = foamy(&mut pond, &foam, 2.);
    let mut peak = 0.;
    let mut seam = 0.;
    let mut switch = 0.;
    for (x, y, p) in image.enumerate_pixels() {
        if x == 0 || p[2] < 200 || image.get_pixel(x - 1, y)[2] < 200 {
            continue;
        }
        let rate = linear(p[0]);
        peak = f64::max(peak, rate);
        seam = f64::max(seam, (rate - linear(image.get_pixel(x - 1, y)[0])).abs());
        switch = f64::max(switch, linear(p[1]));
    }
    assert!(
        peak > 0.1 && seam < 0.08 * peak && switch < 0.002,
        "fading at {peak:.3}, jumps of {seam:.3} at a cell edge and {switch:.3} between maps"
    );
}

/// A chart of old foam can outlast the wash that carried it.
#[test]
fn a_drained_edge_does_not_stand_in_white_foam() {
    let mut pond = Pond::new();
    let chart =
        water_chart("fn style_water(w:Water)->vec3f {return vec3f(w.foam,water_foam(w).x,1.);}");
    pond.stage
        .renderer
        .set_style(&pond.stage.gpu, chart, &mut ())
        .unwrap();
    let foam = layers(3.);
    let [wet, drained] = [0.02, 0.0003].map(|depth| {
        pond.stage.world = Domain::new_empty(move |_: [f64; 2]| Column {
            height: -depth,
            water_level: Some(0.),
            ..Default::default()
        });
        let image = foamy(&mut pond, &foam, 2.);
        let mut n = 0;
        let mut white = 0;
        for p in image.pixels().filter(|p| p[2] > 220) {
            n += 1;
            white += usize::from(p[1] > 180);
        }
        assert!(n > 50_000, "only {n} wet samples at {depth} m");
        white
    });
    assert!(
        wet > 30_000 && drained < wet / 20,
        "{wet} white under a wash, {drained} left in a 0.3 mm film"
    );
}

#[test]
fn a_small_still_pool_has_one_level_surface() {
    let mut stage = Stage::new();
    let chart = water_chart(
        "fn style_water(w:Water)->vec3f {
            let r=water_ripples(w);
            let bad=max(length(w.n.xz+r.slope),max(r.hidden,w.geo_var));
            return vec3f(1000.*abs(w.p.y),100.*max(bad,max(w.foam,w.air)),1.);
        }",
    );
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .unwrap();
    for depth in [0.012, 0.07] {
        stage.world = Domain::new_empty(move |[x, z]: [f64; 2]| {
            let rr = ((x + 0.053) / 0.42).powi(2) + ((z - 0.04) / 0.32).powi(2);
            Column {
                height: depth * (rr.min(2.) - 1.),
                water_level: Some(0.),
                soil: [0., 0.8, 0., 0.],
                ..Default::default()
            }
        });
        let image = stage.seen(&view(0.9, 1.5), SIZE, &[]).unwrap();
        let mut flat = 0;
        let mut peaks = 0;
        for pixel in image.pixels().filter(|p| p[2] > 220) {
            flat += usize::from(pixel[0] < 20 && pixel[1] < 20);
            peaks += usize::from(pixel[0] > 120 || pixel[1] > 120);
        }
        assert!(
            flat > 3000 && peaks < 10,
            "{depth} m, {flat} level samples and {peaks} raised, tilted or aerated"
        );
    }
}

#[test]
fn a_cutaway_looks_through_the_side_of_the_pool() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|[_, z]: [f64; 2]| {
        if z < 0. {
            Column {
                height: -4.,
                ..Default::default()
            }
        } else {
            Column {
                height: 0.,
                water_level: Some(1.),
                ..Default::default()
            }
        }
    });
    let chart = water_chart("fn style_water(w:Water)->vec3f {return vec3f(w.n.y,abs(w.n.z),1.);}");
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .unwrap();
    let camera = Orbit {
        target: Location::new(0., 0.5, 0.),
        ..view(0., 2.)
    };
    let image = stage.seen(&camera, SIZE, &[]).unwrap();
    let img = &image;
    let band = |y| (40..SIZE[0] - 40).map(move |x| img.get_pixel(x, y));
    let mid = band(SIZE[1] / 2)
        .filter(|p| p[2] > 220 && p[1] > 230 && p[0] < 100)
        .count();
    let under = band(SIZE[1] - 8).filter(|p| p[2] > 220).count();
    assert!(
        mid > 380 && under < 10,
        "{mid} side pixels, {under} below the tank floor, middle {:?}",
        image.get_pixel(SIZE[0] / 2, SIZE[1] / 2)
    );
    // With the real water material a mark inside the tank stays on
    // the line of sight, without the sky or a refracted floor over it.
    let marked = Style {
        light:
            "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {return m.albedo;}"
                .into(),
        ground: "fn style_ground(g:Ground)->Material {return material(vec3f(0.),1.,0.,g.n);}"
            .into(),
        sky: "fn style_sky(ray:vec3f)->vec3f {return vec3f(0.,0.,1.);}".into(),
        ..chart_style()
    };
    stage
        .renderer
        .set_style(&stage.gpu, marked, &mut ())
        .unwrap();
    let mut solids = mark(&stage, 0.3, [0.39, 0.61], 0.7);
    let (image, _) = draw_settings(&mut stage, &camera, SIZE, Settings::default(), &mut solids);
    let middle = image.get_pixel(SIZE[0] / 2, SIZE[1] / 2);
    assert!(
        middle[0] > 180 && middle[2] < 80,
        "submerged mark {middle:?}"
    );
}

/// A wet corner between tile levels can be rounded down by a quarter
/// metre along a four-metre drop. Its level and liquid stay unchanged.
#[test]
fn a_rounded_sill_cannot_grow_a_tooth_of_water() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|[_, z]: [f64; 2]| Column {
        height: if z < 0. { -4. } else { 0. },
        water_level: (z >= 0.).then_some(0.15),
        ..Default::default()
    });
    let chart = water_chart(
        "fn style_water(w:Water)->vec3f {
            let below=w.p.y< -0.01;
            return vec3f(select(0.,1.,below),select(1.,0.,below),1.);
        }",
    );
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .unwrap();
    let camera = Orbit {
        target: Location::new(0., 0., 0.),
        ..view(0., 1.45)
    };
    stage.world.mesh(Location::ZERO, 1800., 2, &mut stage.mesh);
    let mut changed = 0;
    for piece in &stage.mesh.pieces {
        if piece.level != 0 || piece.wet == 0 {
            continue;
        }
        let first = piece.slot as usize * oxel_ground::POSTS;
        for v in &mut stage.mesh.vertices[first..first + oxel_ground::POSTS] {
            let [x, z] = [
                v.position[0] + piece.corner[0],
                v.position[2] + piece.corner[1],
            ];
            if x.abs() < 0.04 && (z - 0.5 * oxel_ground::CELL as f32).abs() < 0.01 {
                v.position[1] -= 0.25;
                v.water += 0.25;
                changed += 1;
            }
        }
    }
    assert!(changed > 0);
    let (image, _) = draw_prepared(&mut stage, &camera, SIZE, Settings::default(), &mut (), &[]);
    let side = image.pixels().filter(|p| p[1] > 220 && p[2] > 220).count();
    let below = image
        .pixels()
        .filter(|p| p[0] > 220 && p[2] > 220 && p[1] < 30)
        .count();
    assert!(
        side > 3000 && below < 10,
        "{side} side pixels, {below} below the sill"
    );
}

/// Air behind a tank cannot tint the background any further. Sunlight
/// reaches the eye from within the water even against a black background.
#[test]
fn a_section_stops_at_the_other_side_of_the_tank() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|[_, z]: [f64; 2]| Column {
        height: 0.,
        water_level: (0. ..1.5).contains(&z).then_some(1.),
        ..Default::default()
    });
    stage
        .renderer
        .set_style(&stage.gpu, marker_style(), &mut ())
        .unwrap();
    let camera = Orbit {
        target: Location::new(0., 0.5, 0.),
        ..view(0., 2.)
    };
    let mut colour = |z| {
        let mut wall = mark(&stage, 1., [0.1, 0.9], z);
        let (image, _) = draw_settings(&mut stage, &camera, SIZE, Settings::default(), &mut wall);
        image.get_pixel(SIZE[0] / 2, SIZE[1] / 2).0
    };
    let near = colour(2.);
    let far = colour(7.);
    assert!(
        near[0] > 170 && near[0].abs_diff(far[0]) <= 8 && near[1] >= 15,
        "wall just behind the tank {near:?}, five metres farther {far:?}"
    );
}

/// Look up through the exposed side of a muddy flume, just before
/// the drop. The chart averages both sides of the ledge in one texel.
/// The incoming light still passes through the full entry column.
#[test]
fn mud_reaches_the_last_cell_of_a_spill() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|[x, z]: [f64; 2]| {
        let inside = x < 0. && z >= 0.;
        Column {
            height: if inside { 0. } else { -4. },
            water_level: inside.then_some(0.16),
            ..Default::default()
        }
    });
    stage
        .renderer
        .set_style(&stage.gpu, marker_style(), &mut ())
        .unwrap();
    let camera = Orbit {
        yaw: 0.28,
        target: Location::new(-0.3, 0.08, 0.07),
        ..view(-0.27, 2.1)
    };
    stage.world.mesh(Location::ZERO, 1800., 2, &mut stage.mesh);
    for v in &mut stage.mesh.vertices {
        if v.liquid > 0. {
            v.sediment[1] = 0.015;
        }
    }
    let mut wall = mark(&stage, 1., [0.03, 0.52], 0.45);
    let (image, lens) = draw_prepared(
        &mut stage,
        &camera,
        SIZE,
        Settings::default(),
        &mut wall,
        &[],
    );
    let red = |x: f64, y: f64| {
        let at = Location::new(x, y, 0.07).relative_to(stage.mesh.anchor);
        let pos = project_px(lens.view_proj_f64, at.into(), SIZE).unwrap();
        let p = image.get_pixel(pos.x as u32, pos.y as u32);
        p[0] > 200 && p[1] < 50
    };
    let mut visible = 0;
    let mut through = 0;
    for i in 0..100 {
        let x = -0.078 - 0.004 * f64::from(i);
        visible += usize::from(red(x, 0.23));
        through += usize::from(red(x, 0.08));
    }
    assert!(
        visible >= 95 && through <= 1,
        "{visible} red above, {through} through the mud"
    );
}

/// At a wall over a level bed the outermost post is half full. The
/// front ends close to the floor. A small eddy cannot turn a strip
/// of the section into a waterfall.
#[test]
fn a_flat_tank_has_one_continuous_section() {
    let mut stage = Stage::new();
    let chart = water_chart(
        "fn style_water(w:Water)->vec3f {
        return vec3f(select(0.,1.,w.cut),abs(w.n.z),1.);
    }",
    );
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .unwrap();
    let camera = Orbit {
        target: Location::new(0., 0.5, 0.),
        ..view(0., 2.)
    };
    stage.world = Domain::new_empty(|[x, z]: [f64; 2]| Column {
        height: 0.,
        water_level: (z >= 0.).then_some(1. + 0.004 * (8. * x).sin()),
        ..Default::default()
    });
    let image = stage.seen(&camera, SIZE, &[]).unwrap();
    let cut = (40..SIZE[0] - 40)
        .map(|x| image.get_pixel(x, SIZE[1] / 2))
        .filter(|p| p[0] > 230 && p[1] > 230 && p[2] > 220)
        .count();
    assert!(
        cut > 390,
        "{cut} of 400 pixels show the cut through the tank"
    );
}

/// A stream leaves the ledge at its measured horizontal speed. Seen
/// from the open side of the channel the sheet must reach the pool.
#[test]
fn a_spill_crosses_the_air_in_profile() {
    let mut stage = Stage::new();
    stage.observer = Some(Location::ZERO);
    let half = 5. * oxel_ground::CELL;
    stage.world = Domain::new_box(
        move |[x, z]: [f64; 2]| {
            let side = x.abs() > half;
            let floor = if z < 0. || side { -4. } else { 0. };
            Column {
                height: floor,
                water_level: (!side).then_some(if z < 0. { -3. } else { 0.5 }),
                hardness: 1.,
                ..Default::default()
            }
        },
        [[-half, -6.], [half, 6.]],
    );
    for _ in 0..20 {
        stage.world.step_empty(1. / 60., Location::ZERO);
    }
    let chart = water_chart(
        "fn style_water(w:Water)->vec3f {
        let falling=w.p.z< -0.16 && w.p.y< -0.25 && w.p.y> -2.6;
        let wall=abs(w.p.z)<0.10 && w.p.y< -0.25 && w.p.y> -2.6;
        return vec3f(select(0.,1.,falling),select(0.,1.,wall),1.);
    }",
    );
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .unwrap();
    for sign in [-1., 1.] {
        let camera = Orbit {
            yaw: sign * std::f64::consts::FRAC_PI_2,
            target: Location::new(0., -1.25, -0.65),
            ..view(0., 4.2)
        };
        let image = stage.seen(&camera, SIZE, &[]).unwrap();
        let mut rows = 0;
        let mut most = 0;
        let mut area = 0;
        for y in 0..SIZE[1] {
            let span = (0..SIZE[0])
                .filter(|&x| image.get_pixel(x, y)[0] > 220 && image.get_pixel(x, y)[2] > 220)
                .count();
            rows = if span >= 3 { rows + 1 } else { 0 };
            most = most.max(rows);
            area += span;
        }
        assert!(
            most >= 140,
            "a sheet seen in profile covers {most} continuous rows and {area} samples"
        );
        // A cut through the last wet column must also end at the lip.
        let edge = image.pixels().filter(|p| p[1] > 220 && p[2] > 220).count();
        println!("side {sign}, {most} rows, {area} samples, {edge} samples on the wall");
        assert!(
            edge < 25,
            "a line of water extends down the wall over {edge} pixels"
        );
    }
    // Look back at the ledge from the air behind the stream. The
    // height field must not leave a second, vertical sheet on the wall.
    let under = Orbit {
        target: Location::new(0., -1.25, 0.),
        ..view(0., 0.30)
    };
    let image = stage.seen(&under, SIZE, &[]).unwrap();
    let wall = image.pixels().filter(|p| p[1] > 220 && p[2] > 220).count();
    assert!(
        wall < 25,
        "a second curtain covers {wall} pixels of the wall"
    );
}

/// Water going over a ledge used to draw its full pattern in a single
/// cell and stretch that cell down the whole drop.
#[test]
fn a_falling_sheet_has_moving_detail_down_its_face() {
    let mut stage = Stage::new();
    stage.world = Domain::new_box(
        |[_, z]: [f64; 2]| {
            let y = if z < 0. { -1.8 } else { 1.2 };
            Column {
                height: y,
                water_level: Some(y + 0.27),
                ..Default::default()
            }
        },
        [[-2.; 2], [2.; 2]],
    );
    for _ in 0..6 {
        stage.world.step_empty(1. / 60., Location::ZERO);
    }
    let chart = water_chart(
        "fn style_water(w:Water)->vec3f {
            let r=water_ripples(w);
            return vec3f(0.5+2.*r.slope.y,abs(w.n.z),1.);
        }",
    );
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .unwrap();
    let [a, b] = [0.3, 0.36].map(|time| {
        stage.time = time;
        stage.seen(&view(0., 1.8), SIZE, &[]).unwrap()
    });
    let (mut count, mut down, mut moving) = (0, 0, 0);
    for x in 110..370 {
        for y in 50..210 {
            let p = a.get_pixel(x, y);
            if p[2] > 230 {
                count += 1;
                down += u32::from(p[0].abs_diff(a.get_pixel(x, y + 7)[0]));
                moving += u32::from(p[0].abs_diff(b.get_pixel(x, y)[0]));
            }
        }
    }
    assert!(
        count > 30_000 && down > count * 4 && moving > count * 5,
        "{count} samples, total variation {down} vertically and {moving} over time"
    );
}

#[test]
fn the_lip_of_a_drop_does_not_tilt_the_pool_below() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|[_, z]: [f64; 2]| {
        let floor = if z < 0. { -0.25 } else { 2.75 };
        Column {
            height: floor,
            water_level: Some(floor + 0.25),
            ..Default::default()
        }
    });
    for _ in 0..6 {
        stage.world.step_empty(1. / 60., Location::ZERO);
    }
    let chart = water_chart(
        "fn style_water(w:Water)->vec3f {
            let face=normalize(cross(dpdy(w.p),dpdx(w.p)));
            let base=w.p.y<1. && abs(face.y)>0.92 && w.p.z> -0.28 && w.p.z< -0.071;
            return vec3f(length(cross(w.n,face)),0.,select(0.,1.,base));
        }",
    );
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .unwrap();
    let camera = Orbit {
        target: Location::new(0., 0., -0.16),
        ..view(0.46, 1.6)
    };
    let image = stage.seen(&camera, SIZE, &[]).unwrap();
    let mut pool = 0;
    let mut leaning = 0;
    for p in image.pixels().filter(|p| p[2] > 220) {
        pool += 1;
        leaning += usize::from(p[0] > 90);
    }
    assert!(
        pool > 1000 && leaning < 20,
        "{leaning} of {pool} level samples tilted by the drop"
    );
}

/// Wind displaces the mesh and contributes one analytic slope per pixel.
/// Those triangles must not put a second slope into the level pond.
#[test]
fn wind_bends_a_reflection_only_once() {
    let mut stage = pool(1.5);
    let chart = water_chart(
        "fn style_water(w:Water)->vec3f {
            let r=water_ripples(w);
            return vec3f(10.*length(w.n.xz),4.*length(r.slope),1.);
        }",
    );
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .unwrap();
    stage.wind = [4.6, 0.];
    stage.time = 0.5;
    let image = stage.seen(&view(0.26, 6.), SIZE, &[]).unwrap();
    let (mut water, mut waves, mut twice) = (0, 0, 0);
    for p in image.pixels().filter(|p| p[2] > 220) {
        water += 1;
        waves += usize::from(p[1] > 50);
        twice += usize::from(p[0] > 50);
    }
    assert!(
        water > 40_000 && waves > water / 4 && twice < water / 1000,
        "{water} wet samples, {waves} in wind and {twice} bent twice"
    );
}

/// Aim the cone of a short wave continuously across the horizon.
#[test]
fn a_trough_keeps_the_reflection_of_the_shore() {
    let mut stage = pool(1.);
    let chart = Style {
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {return m.albedo;}".into(),
        water: "fn style_water(w:Water)->vec3f {
            let y=(w.uv.x-0.5)*0.48;
            let ray=normalize(vec3f(0.,y,1.));
            return water_reflect(w.p,normalize(w.view+ray),ray,0.0025,w.pixel,w.uv*frame.viewport.xy);
        }".into(),
        sky: "fn style_sky(ray:vec3f)->vec3f {return vec3f(0.,0.,1.);}".into(),
        ..chart_style()
    };
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .unwrap();
    let mut solids = mark(&stage, 6., [-1., 2.], 3.);
    let (image, _) = draw_settings(
        &mut stage,
        &view(0.35, 5.),
        SIZE,
        Settings::default(),
        &mut solids,
    );
    let mut worst = 0;
    let mut missed = 0;
    for y in 130..150 {
        for x in 210..270 {
            let pixel = image.get_pixel(x, y);
            missed += usize::from(pixel[0] < 120 || pixel[2] > 120);
            worst = worst.max(pixel[0].abs_diff(image.get_pixel(x + 1, y)[0]));
        }
    }
    assert!(
        missed < 12 && worst < 20,
        "{missed} missed shore samples, worst step {worst}"
    );
}

/// A far shore alternates between bright and dark trunks, about a
/// pixel wide. A broad cone sees many of them at once as it turns.
#[test]
fn a_rough_reflection_averages_a_distant_shore() {
    let mut stage = pool(1.);
    let chart = Style {
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {
            return vec3f(step(0.,sin(22.*p.x)),0.,0.);
        }".into(),
        water: "fn style_water(w:Water)->vec3f {
            var ray=normalize(vec3f(1.7*(w.uv.x-0.5),0.195,1.));
            if w.uv.y>0.6 {
                let q=unproject(vec2f(0.5*(w.uv.x-0.5),0.1),frame.phase.w/150.);
                ray=normalize(q-w.p);
            }
            return water_reflect(w.p,normalize(w.view+ray),ray,0.004,w.pixel,w.uv*frame.viewport.xy);
        }".into(),
        sky: "fn style_sky(ray:vec3f)->vec3f {return vec3f(0.,0.,1.);}".into(),
        ..chart_style()
    };
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .unwrap();
    let mut solids = mark(&stage, 65., [-1., 28.], 40.);
    let (image, _) = draw_settings(
        &mut stage,
        &view(0.24, 5.),
        SIZE,
        Settings::default(),
        &mut solids,
    );
    let mut lit = 0;
    let mut energy = 0;
    let mut count = 0;
    for y in 135..150 {
        for x in 130..350 {
            let p = image.get_pixel(x, y)[0];
            lit += u32::from(p);
            energy += u32::from(p.abs_diff(image.get_pixel(x + 1, y)[0]));
            count += 1;
        }
    }
    assert!(
        lit > 100 * count && energy < 5 * count,
        "{count} samples, mean red {}, adjacent change {}",
        lit / count,
        energy / count
    );
    // Even when the centre has just left the screen a wide cone
    // can still see the wall. Turning it must not uncover a hard rim.
    let mut jump = 0.;
    let mut span = 0.;
    for y in 170..185 {
        let red = |x| linear(image.get_pixel(x, y)[0]);
        for x in 120..360 {
            jump = f64::max(jump, (red(x + 1) - red(x)).abs());
        }
        span = f64::max(span, red(360) - red(120));
    }
    assert!(
        span > 0.15 && jump < 0.05,
        "turning past the screen changes red by {span:.3}, at most {jump:.3} per sample"
    );
}

/// Turn along a bank with closely spaced trunks. The reflected shore
/// reaches both frame edges for a still pool and for short ripples.
#[test]
fn a_turn_keeps_the_shore_at_both_edges() {
    let mut stage = pool(1.);
    let chart = Style {
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {
            let trunks=0.6+0.4*step(0.,sin(4.*p.x));
            return vec3f(m.albedo.r*trunks,0.,0.);
        }"
        .into(),
        water: "fn style_water(w:Water)->vec3f {
            let ray=reflect(-w.view,w.n);
            let px=w.uv*frame.viewport.xy;
            let sharp=water_reflect(w.p,w.n,ray,0.,w.pixel,px);
            let rough=water_reflect(w.p,w.n,ray,0.0016,w.pixel,px);
            return vec3f(sharp.r,rough.r,1.);
        }"
        .into(),
        sky: "fn style_sky(ray:vec3f)->vec3f {return vec3f(0.);}".into(),
        ..chart_style()
    };
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .unwrap();
    let mut solids = mark(&stage, 140., [-1., 9.], 45.);
    let mut worst = 1.;
    for yaw in [-0.18, -0.09, 0., 0.09, 0.18] {
        let camera = Orbit {
            yaw,
            ..view(0.16, 18.)
        };
        let (image, _) = draw_settings(&mut stage, &camera, SIZE, Settings::default(), &mut solids);
        for right in [false, true] {
            for channel in [0, 1] {
                let land = |start: u32| {
                    let mut sum = 0.;
                    for col in start..start + 8 {
                        let x = if right { SIZE[0] - 1 - col } else { col };
                        for y in 90..200 {
                            let p = image.get_pixel(x, y);
                            if p[2] > 230 {
                                sum += linear(p[channel]);
                            }
                        }
                    }
                    sum
                };
                let (edge, inner) = (land(0), land(24));
                println!(
                    "yaw {yaw} right {right} channel {channel} edge {edge:.1} inner {inner:.1}"
                );
                assert!(inner > 50.);
                worst = f64::min(worst, edge / inner);
            }
        }
    }
    assert!(
        worst > 0.85,
        "share of reflected shore at the edge {worst:.3}"
    );
}

/// A rough wave turns its reflection towards the underside of a bumper.
/// When the centre ray passes the bottom edge, only half the reflected
/// cone should have lost sight of it.
#[test]
fn a_rough_reflection_fades_across_the_bumper() {
    let mut stage = pool(1.);
    let chart = Style {
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {
            return m.albedo;
        }".into(),
        water: "fn style_water(w:Water)->vec3f {
            // Vary the aim smoothly across the image. The edge is at y=0.3.
            let toward=vec3f(w.p.x,0.3+0.8*(w.uv.x-0.5),2.);
            let ray=normalize(toward-w.p);
            return water_reflect(w.p,normalize(w.view+ray),ray,0.0016,w.pixel,w.uv*frame.viewport.xy);
        }".into(),
        sky: "fn style_sky(ray:vec3f)->vec3f {return vec3f(0.,0.,1.);}".into(),
        ..chart_style()
    };
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .unwrap();
    let mut solids = mark(&stage, 8., [0.3, 1.5], 2.);
    let (image, _) = draw_settings(
        &mut stage,
        &view(0.19, 6.),
        SIZE,
        Settings::default(),
        &mut solids,
    );
    let mut jump = 0.;
    let mut halfway = 0.;
    let mut span = 0.;
    for y in 137..157 {
        let red = |x| linear(image.get_pixel(x, y)[0]);
        for x in 100..380 {
            jump = f64::max(jump, (red(x + 1) - red(x)).abs());
        }
        halfway += 0.05 * red(240);
        span += 0.05 * (red(380) - red(100));
    }
    // The aim moves less than 2 mm per pixel over a footprint
    // wider than 15 cm. A tenth of the image cannot vanish in one step.
    assert!(
        span > 0.5 && (0.3..0.7).contains(&halfway) && jump < 0.1,
        "mean near the edge {halfway:.3}, span {span:.3}, largest step {jump:.3}"
    );
}

/// A coloured wall filling the rough reflection cone over wind-rippled water
/// within 12 m must keep vivid reflection colour instead of fading into sky or
/// stepping over the silhouette on coarse march steps.
#[test]
fn a_close_coloured_wall_stays_vivid_over_rippled_water() {
    let mut stage = pool(1.);
    let camera = Orbit {
        fov: 1.0,
        ..view(0.18, 5.0)
    };
    // At z = 1.5 the reflected cone (spread ~ 0.219 rad, along ~ 3.3..4.2 m) spans
    // +/- 0.73..0.91 m around wall_y in [0.9, 1.4], staying strictly inside [0.0, 2.6].
    let mut solids = mark(&stage, 8., [0.0, 2.6], 1.5);
    let reflect_row = |view_proj: glam::DMat4, anchor: Location, wall_y: f64| -> u32 {
        // Mirrored wall point below the y = 0 water plane projects to the exact reflected row.
        let at = Location::new(0., -wall_y, 1.5).relative_to(anchor);
        project_px(view_proj, at.into(), SIZE)
            .expect("reflected wall point on screen")
            .y
            .round()
            .clamp(0., f64::from(SIZE[1] - 1)) as u32
    };
    let mean_rgb = |img: &image::RgbaImage, y0: u32, y1: u32| -> [f64; 3] {
        let mut sum = [0.0f64; 3];
        let mut n = 0u64;
        for y in y0..y1 {
            for x in 120..(SIZE[0] - 120) {
                let p = img.get_pixel(x, y).0;
                for c in 0..3 {
                    sum[c] += f64::from(p[c]);
                }
                n += 1;
            }
        }
        sum.map(|s| s / n.max(1) as f64)
    };

    // 1. Direct high-spread cone (spread.x ~ 0.219, matching wind-rippled capillary
    //    spread at a close boat hull) against pure blue sky, compared against the
    //    same uniform red wall at narrow spread (hidden = 0.0004).
    let chart_for = |hidden: &'static str| Style {
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {
            return m.albedo;
        }"
        .into(),
        water: format!(
            "fn style_water(w:Water)->vec3f {{
            let ray=reflect(-w.view,vec3f(0.,1.,0.));
            return water_reflect(w.p,vec3f(0.,1.,0.),ray,{hidden},w.pixel,w.uv*frame.viewport.xy);
        }}"
        )
        .into(),
        sky: "fn style_sky(ray:vec3f)->vec3f {return vec3f(0.,0.,1.);}".into(),
        ..chart_style()
    };
    stage
        .renderer
        .set_style(&stage.gpu, chart_for("0.0004"), &mut solids)
        .unwrap();
    let (ref_img, lens) =
        draw_settings(&mut stage, &camera, SIZE, Settings::default(), &mut solids);
    let y0 = reflect_row(lens.view_proj_f64, stage.mesh.anchor, 0.9);
    let y1 = reflect_row(lens.view_proj_f64, stage.mesh.anchor, 1.4);
    assert!(y1 > y0 + 8, "expected reflected wall band, got {y0}..{y1}");
    let ref_rgb = mean_rgb(&ref_img, y0, y1);
    let ref_rb = ref_rgb[0] - ref_rgb[2];

    stage
        .renderer
        .set_style(&stage.gpu, chart_for("0.012"), &mut solids)
        .unwrap();
    let (chart_img, _) = draw_settings(&mut stage, &camera, SIZE, Settings::default(), &mut solids);
    let chart_rgb = mean_rgb(&chart_img, y0, y1);
    let chart_rb = chart_rgb[0] - chart_rgb[2];
    println!(
        "close rippled wall chart over rows {y0}..{y1}: ref(0.0004) rgb={ref_rgb:.1?} R-B={ref_rb:.2} | rough(0.012) rgb={chart_rgb:.1?} R-B={chart_rb:.2}"
    );

    // 2. Low hull-height strip ([0.25, 0.55] at z = 2.5, camera at range 6.5) with
    //    broad = 1.0 (hidden = 0.0008, spread ~ 0.057, well below rough_fade):
    //    isolates `coarse = 1. - rough_fade` so coarse ray steps cannot jump over
    //    a low silhouette at 2..3 m along the reflected ray.
    let hull_cam = Orbit {
        fov: 1.0,
        ..view(0.18, 6.5)
    };
    let mut low_hull = mark(&stage, 8., [0.25, 0.55], 2.5);
    stage
        .renderer
        .set_style(&stage.gpu, chart_for("0.0008"), &mut low_hull)
        .unwrap();
    let (hull_img, hull_lens) = draw_settings(
        &mut stage,
        &hull_cam,
        SIZE,
        Settings::default(),
        &mut low_hull,
    );
    let hull_row = |wall_y: f64| -> u32 {
        let at = Location::new(0., -wall_y, 2.5).relative_to(stage.mesh.anchor);
        project_px(hull_lens.view_proj_f64, at.into(), SIZE)
            .expect("reflected low hull on screen")
            .y
            .round()
            .clamp(0., f64::from(SIZE[1] - 1)) as u32
    };
    let hy0 = hull_row(0.32);
    let hy1 = hull_row(0.48);
    assert!(
        hy1 > hy0 + 2,
        "expected reflected low-hull band, got {hy0}..{hy1}"
    );
    let hull_rgb = mean_rgb(&hull_img, hy0, hy1);
    let hull_rb = hull_rgb[0] - hull_rgb[2];
    println!("close low hull chart over rows {hy0}..{hy1}: rgb={hull_rgb:.1?} R-B={hull_rb:.2}");

    // 3. Full Natural water shader under brisk wind (10 m/s) at full resolution.
    stage
        .renderer
        .set_style(&stage.gpu, Style::natural(), &mut solids)
        .unwrap();
    let mut settings = Settings::default();
    settings.picture.water.half_mirrors = false;
    settings.time = 0.5;
    settings.falling.wind = [0., 0.];
    let (calm_img, _) = draw_settings(&mut stage, &camera, SIZE, settings, &mut solids);
    settings.falling.wind = [10., 0.];
    let (wind_img, _) = draw_settings(&mut stage, &camera, SIZE, settings, &mut solids);
    let calm_rgb = mean_rgb(&calm_img, y0, y1);
    let wind_rgb = mean_rgb(&wind_img, y0, y1);
    let calm_rb = calm_rgb[0] - calm_rgb[2];
    let wind_rb = wind_rgb[0] - wind_rgb[2];
    let mut wind_diff = 0u64;
    for y in y0..y1 {
        for x in 120..(SIZE[0] - 120) {
            if calm_img.get_pixel(x, y).0 != wind_img.get_pixel(x, y).0 {
                wind_diff += 1;
            }
        }
    }
    println!(
        "close rippled wall natural: calm rgb={calm_rgb:.1?} R-B={calm_rb:.2} | wind rgb={wind_rgb:.1?} R-B={wind_rb:.2} (diff_px={wind_diff})"
    );
    assert!(
        ref_rb > 200. && chart_rb >= 0.85 * ref_rb,
        "close high-spread reflection lost wall colour into sky/coarse steps: ref={ref_rb:.2}, rough={chart_rb:.2}"
    );
    // The 0.30 m strip covers the central +/-1 sigma of the 0.057 rad cone at ~2.4 m
    // (outer tails see sky), so it must stay strongly red-dominant rather than stepping
    // over the strip into blue sky.
    assert!(
        hull_rb > 50.,
        "coarse march stepped over close low-hull silhouette: low_hull={hull_rb:.2}"
    );
    assert!(
        wind_diff > 100 && calm_rb > 15. && wind_rb >= 0.55 * calm_rb,
        "natural wind-rippled reflection faded close coloured wall: calm={calm_rb:.2}, wind={wind_rb:.2}, diff_px={wind_diff}"
    );
}

/// Refracted rays that leave the bottom of the screen fall back to `bed_at_wide`
/// (`style_bed`). Through clear water both bare rock (`soil = 0`) and gravel/sand
/// beds must retain scanned texture contrast and continuous colour matching the
/// directly visible `style_ground` bed immediately above them.
#[test]
fn a_submerged_bed_keeps_rock_and_soil_texture_through_clear_water() {
    let region_stats = |img: &image::RgbaImage, y0: u32, y1: u32| -> (f64, [f64; 3]) {
        let mut grad = 0.0f64;
        let mut rgb = [0.0f64; 3];
        let mut n = 0u64;
        let lum = |x: u32, y: u32| -> f64 {
            let p = img.get_pixel(x, y).0;
            0.2126 * f64::from(p[0]) + 0.7152 * f64::from(p[1]) + 0.0722 * f64::from(p[2])
        };
        for y in y0..(y1 - 1) {
            for x in 80..(SIZE[0] - 80 - 1) {
                let c = lum(x, y);
                grad += (lum(x + 1, y) - c).abs() + (lum(x, y + 1) - c).abs();
                let p = img.get_pixel(x, y).0;
                for ch in 0..3 {
                    rgb[ch] += f64::from(p[ch]);
                }
                n += 1;
            }
        }
        let inv = 1. / n.max(1) as f64;
        (grad * inv, rgb.map(|s| s * inv))
    };

    let camera = view(0.45, 4.0);
    let mut settings = Settings::default();
    settings.picture.water.half_mirrors = false;
    settings.picture.water.dissolved = 0.;
    settings.picture.water.dust = 0.;

    for (label, soil, hardness, joints) in [
        ("bare_rock", [0.0f64; 4], 0.6f64, 0.35f64),
        ("gravel_sand", [0.6, 0.4, 0.0, 0.0], 0.5, 0.0),
    ] {
        let mut stage = Stage::new();
        stage.world = Domain::new_empty(move |_: [f64; 2]| Column {
            height: -1.5,
            water_level: Some(0.),
            soil,
            hardness,
            joints,
            ..Default::default()
        });
        let mut solids = Solids::default();
        let (img, _) = draw_settings(&mut stage, &camera, SIZE, settings, &mut solids);
        // Upper band: refracted lookup stays inside the viewport (`visible = 1`, `style_ground`).
        // Bottom band: Snell refraction bends below `uv.y = 1` (`visible = 0`, `style_bed`).
        let (vis_detail, vis_rgb) = region_stats(&img, 140, 185);
        let (bed_detail, bed_rgb) = region_stats(&img, SIZE[1] - 42, SIZE[1] - 4);
        let max_shift = (0..3)
            .map(|c| (bed_rgb[c] - vis_rgb[c]).abs())
            .fold(0.0f64, f64::max);
        println!(
            "{label}: visible(style_ground) detail={vis_detail:.2} rgb={vis_rgb:.1?} | refracted(style_bed) detail={bed_detail:.2} rgb={bed_rgb:.1?} shift={max_shift:.2}"
        );
        assert!(
            vis_detail > 2.0 && bed_detail >= 0.60 * vis_detail,
            "{label}: submerged style_bed lost texture contrast vs style_ground: vis={vis_detail:.2}, bed={bed_detail:.2}"
        );
        assert!(
            max_shift < 18.0,
            "{label}: submerged style_bed shifted colour away from style_ground: vis={vis_rgb:.1?}, bed={bed_rgb:.1?}, shift={max_shift:.2}"
        );
    }
}

/// Across 2-way, 3-way, 3-way runner-up, and 4-way mineral share ties, `style_bed`
/// must vary continuously in colour, roughness, surface normal, and cavity/sun
/// shading rather than hard-switching scans at equal adjusted shares.
#[test]
fn style_bed_blends_minerals_smoothly_across_ties() {
    let mut stage = pool(1.);
    let camera = view(1.2, 4.0);
    let style = Style {
        water: "fn style_water(w:Water)->vec3f {
            let t=w.uv.x;
            let row=clamp(i32(floor(w.uv.y*12.)),0,11);
            let band=row/3;
            let out=row%3;
            var mineral=vec4f(0.);
            var pixel=0.2;
            if band==0 {
                // 2-way gravel-to-sand sweep crossing the noise-adjusted tie at label (0.1, 0, 0.1).
                mineral=vec4f(0.01+0.98*t,0.99-0.98*t,0.,0.);
                pixel=0.002;
            } else if band==1 {
                // 3-way tie sweep across gravel, sand and dirt (exact adjusted tie at t=0.5).
                let d=0.40*(t-0.5);
                mineral=vec4f(1./3.+d,1./3.-0.5*d,1./3.-0.5*d,0.);
            } else if band==2 {
                // 3-way runner-up swap: sand and dirt cross while gravel leads within the blend window.
                let d=0.36*(t-0.5);
                mineral=vec4f(0.38,0.31+d,0.31-d,0.);
            } else {
                // 4-way tie sweep across gravel, sand, dirt and mud (exact adjusted tie at t=0.5).
                let d=0.36*(t-0.5);
                mineral=vec4f(0.25+d,0.25-d/3.,0.25-d/3.,0.25-d/3.);
            }
            var g:Ground;
            g.p=vec3f(0.1,0.,0.1);
            g.n=vec3f(0.,1.,0.);
            g.range=4.;
            g.view=vec3f(0.,1.,0.);
            g.spacing=CELL;
            g.label=g.p;
            g.snow_label=g.p;
            g.mineral=mineral;
            g.soil=1.;
            g.dx=vec3f(0.002,0.,0.);
            g.dy=vec3f(0.,0.,0.002);
            g.pixel=pixel;
            g.label_fit=1.;
            g.snow_fit=1.;
            let m=style_bed(g);
            if out==0 { return m.albedo; }
            if out==1 { return vec3f(m.roughness,0.5+0.5*m.n.x,m.open*m.sun); }
            return vec3f(0.5+0.5*m.n.z,m.open,m.sun);
        }"
        .into(),
        ..chart_style()
    };
    let mut solids = Solids::default();
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut solids)
        .unwrap();
    // Sample horizontally at 3x width so quantized smooth crossover gradients stay well below the
    // continuity bar on both hardware and software Vulkan while a hard mineral switch still jumps
    // across a single pixel.
    let size = [SIZE[0] * 3, SIZE[1]];
    let margin = size[0] / 24;
    let (img, _) = draw_settings(&mut stage, &camera, size, Settings::default(), &mut solids);

    let bands = ["2way_gravel_sand", "3way_tie", "3way_runner_up", "4way_tie"];
    let passes = [
        ("albedo", 0.01),
        ("rough_normal_cavity", 0.12),
        ("normal_z_cavity_sun", 0.005),
    ];
    let mut failures = Vec::new();
    for (b_idx, band) in bands.iter().enumerate() {
        for (p_idx, (pass, min_span_2way)) in passes.iter().enumerate() {
            let row = (b_idx * 3 + p_idx) as u32;
            let y = (row * 2 + 1) * size[1] / 24;
            let mut max_jump = [0.0f64; 3];
            let mut lo = [1.0f64; 3];
            let mut hi = [0.0f64; 3];
            for x in margin..(size[0] - margin - 1) {
                let a = img.get_pixel(x, y).0.map(linear);
                let b = img.get_pixel(x + 1, y).0.map(linear);
                for c in 0..3 {
                    max_jump[c] = max_jump[c].max((b[c] - a[c]).abs());
                    lo[c] = lo[c].min(a[c]);
                    hi[c] = hi[c].max(a[c]);
                }
            }
            let worst = max_jump[0].max(max_jump[1]).max(max_jump[2]);
            let span = (hi[0] - lo[0]).max(hi[1] - lo[1]).max(hi[2] - lo[2]);
            println!(
                "style_bed {pass:20} {band:18}: max_step={max_jump:.4?} worst={worst:.4} span={span:.4}"
            );
            if *band == "2way_gravel_sand" && span < *min_span_2way {
                failures.push(format!(
                    "style_bed {pass} {band}: expected material transition span >= {min_span_2way}, got {span:.4}"
                ));
            }
            if worst >= 0.025 {
                failures.push(format!(
                    "style_bed {pass} {band}: discontinuous step across mineral tie: max_step={max_jump:.4?} (worst={worst:.4})"
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A depth gather can round to the adjacent block before the
/// projected coordinate crosses a texel centre. Even very close to the
/// centre the interpolated depths must stay on the plane of the bed.
#[test]
fn a_depth_lookup_crosses_a_texel_centre_smoothly() {
    let mut stage = pool(1.);
    let chart = water_chart(
        "fn style_water(w:Water)->vec3f {
            let p=floor(w.uv*frame.viewport.xy)+0.5;
            let d=vec2f(0.,1.);
            let a=behind_depth((p-d)*frame.viewport.zw);
            let b=behind_depth((p+d)*frame.viewport.zw);
            if a<=0. || b<=a || a<0.85*b { return vec3f(0.); }
            let x=water_depth((p-0.0005*d)*frame.viewport.zw);
            let y=water_depth((p+0.0005*d)*frame.viewport.zw);
            return vec3f(select(0.,1.,abs(x-y)>0.01*(b-a)),1.,1.);
        }",
    );
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .unwrap();
    let image = stage.seen(&view(0.35, 5.), SIZE, &[]).unwrap();
    let (mut jumps, mut n) = (0, 0);
    for p in image.pixels().filter(|p| p[1] > 230 && p[2] > 230) {
        jumps += usize::from(p[0] > 180);
        n += 1;
    }
    println!("{jumps} depth jumps at {n} centres");
    assert!(
        n > 40_000 && jumps * 1000 < n,
        "{jumps} depth jumps at {n} centres"
    );
}

/// Reflected at a grazing angle, a nearly horizontal surface changes
/// depth by many pixel widths between consecutive rows of the picture.
#[test]
fn a_reflected_ramp_has_no_stripes_of_sky() {
    let mut stage = pool(1.);
    let chart = Style {
        light:
            "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {return m.albedo;}"
                .into(),
        water: "fn style_water(w:Water)->vec3f {
            return water_reflect(w.p,w.n,reflect(-w.view,w.n),0.,w.pixel,w.uv*frame.viewport.xy);
        }"
        .into(),
        sky: "fn style_sky(ray:vec3f)->vec3f {return vec3f(0.,0.,1.);}".into(),
        ..chart_style()
    };
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .unwrap();
    // A straight ramp and one with the shallow corrugations of a
    // pressed panel. Seen almost end-on, one pixel can span a large
    // fraction of its length, even through a smooth change of slope.
    for bow in [0., 0.00125] {
        let height = |x: f64, z: f64| 0.23 + 0.03 * x - 0.13 * z + bow * (37. * x + 14. * z).sin();
        let (nx, nz) = if bow == 0. { (1, 1) } else { (100, 24) };
        let mut verts = Vec::new();
        let mut indices = Vec::new();
        for i in 0..=nx {
            let x = 4. * f64::from(i) / f64::from(nx) - 2.;
            for j in 0..=nz {
                let z = 2.4 * f64::from(j) / f64::from(nz) - 1.2;
                let dh = bow * (37. * x + 14. * z).cos();
                verts.push(SolidVertex {
                    position: [x as f32, height(x, z) as f32, z as f32],
                    normal: [(0.03 + 37. * dh) as f32, -1., (-0.13 + 14. * dh) as f32],
                    colour: [1., 0., 0.],
                    rough: 1.,
                    ..Default::default()
                });
                if i < nx && j < nz {
                    let a = i * (nz + 1) + j;
                    let b = a + nz + 1;
                    indices.extend_from_slice(&[a, b + 1, a + 1, a, b, b + 1]);
                }
            }
        }
        let mut solids = Solids::default();
        let shape = solids.shape(&stage.gpu, &verts, &indices);
        solids.restyle(&stage.renderer.kit(&stage.gpu)).unwrap();
        solids.show([Part {
            key: 1,
            shape,
            at: Location::ZERO,
            turn: [0., 0., 0., 1.],
        }]);
        for pitch in [0.07, 0.09, 0.115] {
            let (image, lens) = draw_settings(
                &mut stage,
                &view(pitch, 6.),
                SIZE,
                Settings::default(),
                &mut solids,
            );
            let mut missed = 0;
            let mut n = 0;
            for i in -60..=60 {
                for j in -20..=20 {
                    let x = f64::from(i) * 0.02;
                    let z = f64::from(j) * 0.02;
                    let at = Location::new(x, -height(x, z), z).relative_to(stage.mesh.anchor);
                    let pos = project_px(lens.view_proj_f64, at.into(), SIZE).unwrap();
                    let p = image.get_pixel(pos.x as u32, pos.y as u32);
                    missed += usize::from(p[0] < 180 || p[2] > 85);
                    n += 1;
                }
            }
            println!("bow {bow}, pitch {pitch}, missed {missed}/{n}");
            assert!(
                missed * 100 < n,
                "bow {bow}, pitch {pitch}, sky in {missed} of {n} samples"
            );
        }
    }
}

/// A propagating wave breaks before it can pinch the shallows into
/// points. Its positive and negative excursions together are the height.
#[test]
fn a_wake_cannot_stand_up_in_a_puddle() {
    let mut stage = pool(0.006);
    let look = Style {
        water: "fn style_water(w:Water)->vec3f {
            let crest=wake_lift(0.2,w.depth);
            let trough=wake_lift(-0.2,w.depth);
            return vec3f((crest-trough)/w.depth,20.*abs(wake_lift(0.2,-w.depth)),1.);
        }"
        .into(),
        ..chart_style()
    };
    stage.renderer.set_style(&stage.gpu, look, &mut ()).unwrap();
    let image = stage.seen(&view(0.85, 2.), SIZE, &[]).unwrap();
    let p = image.get_pixel(SIZE[0] / 2, SIZE[1] / 2);
    let ratio = linear(p[0]);
    assert!(
        p[2] > 230 && p[1] < 2 && (0.74..0.82).contains(&ratio),
        "breaking height/depth {ratio:.3}, lift over dry sand {:.3} m",
        linear(p[1]) / 20.
    );
}

/// Tiny sharp rings can blanket an otherwise still pond in pinpricks.
/// Check the steepest one percent of the surface under a steady shower.
#[test]
fn rain_raises_small_rings_instead_of_pits() {
    let mut stage = pool(0.4);
    let look = Style {
        water: "fn style_water(w:Water)->vec3f {
            let r=water_ripples(w);
            return vec3f(2.*length(r.slope),0.,1.);
        }"
        .into(),
        ..chart_style()
    };
    stage.renderer.set_style(&stage.gpu, look, &mut ()).unwrap();
    let mut slopes = Vec::new();
    for time in [0.3, 0.39, 0.48] {
        let settings = Settings {
            time,
            falling: Falling {
                rain: 15. / 3600.,
                from: 1000.,
                ..Default::default()
            },
            ..Settings::default()
        };
        let (image, _) = draw_settings(&mut stage, &view(1.25, 1.05), SIZE, settings, &mut ());
        slopes.extend(
            image
                .pixels()
                .filter(|p| p[2] > 225 && p[1] < 40)
                .map(|p| p[0]),
        );
    }
    slopes.sort_unstable();
    assert!(slopes.len() > 30000);
    let high = linear(slopes[slopes.len() * 99 / 100]) * 0.5;
    let tail = linear(slopes[slopes.len() * 999 / 1000]) * 0.5;
    println!("ring slope, 99th percentile {high:.3}, 99.9th {tail:.3}");
    assert!(
        (0.008..0.085).contains(&high) && tail < 0.14,
        "slopes {high:.3} and {tail:.3}"
    );
}

/// The ray to the bed can pass the edge of a bright marker in front
/// of the water. Its colour must not leak into the transmitted image.
#[test]
fn an_airborne_marker_cannot_appear_in_the_bed() {
    let mut stage = pool(0.9);
    stage
        .renderer
        .set_style(
            &stage.gpu,
            Style {
                sky: "fn style_sky(ray:vec3f)->vec3f {return vec3f(0.);}".into(),
                ..marker_style()
            },
            &mut (),
        )
        .unwrap();
    let mut solids = mark(&stage, 0.18, [0.05, 0.06], 0.);
    for pitch in [0.29, 0.345, 0.42] {
        let camera = view(pitch, 4.65);
        let (image, lens) =
            draw_settings(&mut stage, &camera, SIZE, Settings::default(), &mut solids);
        let at = Location::new(0., 0.06, 0.).relative_to(stage.mesh.anchor);
        let top = project_px(lens.view_proj_f64, at.into(), SIZE).unwrap().y;
        let mut above = 0;
        let mut mark = 0;
        let mut brightest = 0;
        for y in 0..SIZE[1] {
            for x in SIZE[0] / 2 - 22..SIZE[0] / 2 + 22 {
                let [r, g, b, _] = image.get_pixel(x, y).0;
                let red = r.saturating_sub(g.max(b));
                if f64::from(y) < top - 3. {
                    above += usize::from(red > 12);
                    brightest = brightest.max(red);
                } else {
                    mark += usize::from(red > 80);
                }
            }
        }
        println!("pitch {pitch}, {mark} on the mark, {above} in the bed, excess red {brightest}");
        assert!(
            mark >= 12 && above <= 2,
            "{mark} direct, {above} false red samples"
        );
    }
}

/// A bright thin bar in front of a wall. The reflected bar must be
/// as thin as the bar and cover the visible ends that stick out.
#[test]
fn a_thin_rail_has_a_thin_reflection() {
    let mut stage = pool(0.9);
    stage
        .renderer
        .set_style(
            &stage.gpu,
            Style {
                sky: "fn style_sky(ray:vec3f)->vec3f {return vec3f(0.);}".into(),
                water: "fn style_water(w:Water)->vec3f {
            return water_reflect(w.p,w.n,reflect(-w.view,w.n),0.,w.pixel,w.uv*frame.viewport.xy);
        }"
                .into(),
                ..marker_style()
            },
            &mut (),
        )
        .unwrap();
    let mut verts = vec![];
    let mut indices = vec![];
    for (half, low, high, z, colour) in [
        (0.13, 0., 0.30, -0.06, [0., 1., 0.]),
        (0.24, 0.05, 0.06, -0.18, [1., 0., 0.]),
    ] {
        let a = verts.len() as u32;
        verts.extend(
            [(-half, low), (half, low), (half, high), (-half, high)].map(|(x, y)| SolidVertex {
                position: [x, y, z],
                normal: [0., 0., -1.],
                colour,
                rough: 1.,
                ..Default::default()
            }),
        );
        indices.extend_from_slice(&[a, a + 1, a + 2, a, a + 2, a + 3]);
    }
    let mut solids = Solids::default();
    let shape = solids.shape(&stage.gpu, &verts, &indices);
    solids.restyle(&stage.renderer.kit(&stage.gpu)).unwrap();
    solids.show([Part {
        key: 1,
        shape,
        at: Location::ZERO,
        turn: [0., 0., 0., 1.],
    }]);
    for pitch in [0.09, 0.10, 0.12] {
        let camera = Orbit {
            target: Location::new(0., 0.05, 0.),
            ..view(pitch, 1.4)
        };
        let (image, lens) =
            draw_settings(&mut stage, &camera, SIZE, Settings::default(), &mut solids);
        let project = |x: f64, y: f64| {
            let at = Location::new(x, y, -0.18).relative_to(stage.mesh.anchor);
            project_px(lens.view_proj_f64, at.into(), SIZE).unwrap()
        };
        let lo = project(0., -0.05).y;
        let hi = project(0., -0.06).y;
        let mut total = 0;
        let mut seen = 0;
        let mut excess = 0;
        for i in -22..=22 {
            let x = project(0.01 * f64::from(i), -0.055).x as u32;
            let mut found = false;
            for y in lo as u32 - 8..hi as u32 + 12 {
                let [r, g, _, _] = image.get_pixel(x, y).0;
                if r > 130 && r > g {
                    if (lo - 1.5..hi + 1.5).contains(&(f64::from(y) + 0.5)) {
                        found = true;
                    } else {
                        excess += 1;
                    }
                }
            }
            seen += usize::from(found);
            total += 1;
        }
        println!(
            "pitch {pitch}, predicted rows {lo:.1} to {hi:.1}, {seen}/{total} columns found, {excess} outside"
        );
        assert!(
            seen > 40 && excess < 10,
            "{seen} of {total} columns, {excess} samples outside the reflected rail"
        );
    }
}

/// A fold in a pressed sill can join a face seen almost edge-on to
/// another facing the eye. Inverse depth changes slope there without
/// jumping at the point halfway between two pixel centres.
#[test]
fn depth_stays_continuous_where_two_faces_meet() {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(|[x, z]: [f64; 2]| Column {
        height: -0.09 + (z + 0.05 * x).clamp(-1., 0.),
        water_level: Some(0.),
        ..Column::default()
    });
    let chart = water_chart(
        "fn style_water(w:Water)->vec3f {
            let p=floor(w.uv*frame.viewport.xy)+0.5;
            let d=vec2f(0.,1.);
            let a=behind_depth((p-d)*frame.viewport.zw);
            let b=behind_depth(p*frame.viewport.zw);
            let c=behind_depth((p+d)*frame.viewport.zw);
            let e=behind_depth((p+2.*d)*frame.viewport.zw);
            let slope=c-b;
            if a<=0. || slope<0.006*c || slope>0.1*c || b<=a || e<=c {
                return vec3f(0.);
            }
            let lo=min(b-a,e-c);
            let hi=max(b-a,e-c);
            if lo>0.2*slope || hi<0.65*slope || hi>1.5*slope { return vec3f(0.); }
            let x=water_depth((p+0.49*d)*frame.viewport.zw);
            let y=water_depth((p+0.51*d)*frame.viewport.zw);
            return vec3f(select(0.,1.,abs(y-x)>0.08*slope),1.,1.);
        }",
    );
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .expect("a view of the fold");
    for pitch in [0.08, 0.11, 0.14] {
        let image = stage.seen(&view(pitch, 4.), SIZE, &[]).expect("a picture");
        let (mut jumps, mut n) = (0, 0);
        for p in image.pixels().filter(|p| p[1] > 230 && p[2] > 230) {
            jumps += usize::from(p[0] > 180);
            n += 1;
        }
        println!("pitch {pitch} shows {jumps} jumps at {n} folds");
        assert!(n > 30 && jumps * 100 < n, "{jumps} jumps at {n} folds");
    }
}

/// The inside wall of a tank and its floor meet at a right angle.
/// A ray over the flat part of the floor must not follow the wall
/// normal when it reaches the bottom outside the picture.
#[test]
fn a_tank_wall_does_not_tilt_the_floor() {
    let mut stage = Stage::new();
    let corners = [[-6.5, -4.22], [6.5, 4.22]];
    stage.observer = Some(Location::ZERO);
    stage.world = Domain::new_box(
        |[x, z]: [f64; 2]| {
            let wet = x.abs() < 6.5 && z.abs() < 4.22;
            Column {
                height: if wet { 0. } else { 1.05 },
                water_level: wet.then_some(0.9),
                hardness: 1.,
                ..Column::default()
            }
        },
        corners,
    );
    let chart = water_chart(
        "fn style_water(w:Water)->vec3f {
            let ray=refract(-w.view,w.n,1./1.333);
            let floor=w.p.y-w.depth;
            let flat=abs(floor)<0.0001 && fwidth(floor)<0.0001;
            if !flat || w.cut || w.p.z> -3.1 { return vec3f(0.); }
            let path=w.depth*w.bed.y/max(-dot(ray,w.bed),0.06);
            let miss=abs(w.p.y+path*ray.y-floor);
            return vec3f(select(0.,1.,miss>0.005),1.,1.);
        }",
    );
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .expect("a view of the tank floor");
    for pitch in [0.29, 0.42] {
        let camera = Orbit {
            target: Location::new(0., 0.9, 0.),
            yaw: 0.54,
            ..view(pitch, 6.35)
        };
        let image = stage.seen(&camera, SIZE, &[]).expect("a picture");
        let (mut misses, mut n) = (0, 0);
        for p in image.pixels().filter(|p| p[1] > 230 && p[2] > 230) {
            misses += usize::from(p[0] > 180);
            n += 1;
        }
        println!("pitch {pitch} shows {misses} misses at {n} points on the floor");
        assert!(
            n > 500 && misses * 100 < n,
            "{misses} of {n} rays missed the floor"
        );
    }
}

/// At road height the four samples of the bed can differ in reciprocal
/// depth by much more than a shallow sheet separates it from the surface.
/// Turn and move past a single sheet, with a dry screen standing in it.
#[test]
fn a_distant_shallow_sheet_stays_in_front_of_its_bed() {
    let mut stage = pool(0.12);
    let blue = Style {
        // Reverse Z (NEAR = 0.01): fence at ~28 m has z ≈ 3.56e-4, bed beyond
        // 80 m has z <= 1.25e-4. A silhouette pixel that averages fence and
        // distant bed lands strictly in (1.5e-4, 3.2e-4) and lights red.
        finish: "fn style_finish(uv:vec2f)->vec3f {
            let z=behind_depth(uv);
            let leaked=z>1.5e-4 && z<3.2e-4;
            return vec3f(select(0.,1.,leaked),select(0.,1.,z>=3.2e-4),behind_at(uv).b);
        }"
        .into(),
        ..water_chart("fn style_water(w:Water)->vec3f {return vec3f(0.,0.,1.);}")
    };
    stage.renderer.set_style(&stage.gpu, blue, &mut ()).unwrap();
    let mut fence = mark(&stage, 2., [-1., 8.], 20.);
    let (mut checked, mut lost, mut dry, mut covered, mut changed) = (0, 0, 0, 0, 0);
    let (mut edge, mut edge_leaked) = (0, 0);
    let mut previous: Option<(image::RgbaImage, oxel_ground_render::camera::Lens)> = None;
    for i in 0..6 {
        let progress = f64::from(i);
        let pitch = 0.025 + 0.0015 * progress;
        let camera = Orbit {
            target: Location::new(0.3 * progress, 4. - 8. * pitch.sin(), 0.),
            yaw: 0.006 * progress,
            ..view(pitch, 8.)
        };
        let (image, lens) =
            draw_settings(&mut stage, &camera, SIZE, Settings::default(), &mut fence);
        // The mesh and the water pass must agree, even when the slope
        // across a pixel is greater than the water depth.
        for distance in [50., 100., 200., 400.] {
            let at = Location::new(-8., 0., distance);
            let [level, depth] = stage.mesh.water_depth_at(at).unwrap();
            assert!(
                level.abs() < 1e-4 && depth > 0.11,
                "{distance}: {level}, {depth}"
            );
        }
        for (x, y, colour) in image.enumerate_pixels() {
            let (from, ray) = lens.ray([f64::from(x) + 0.5, f64::from(y) + 0.5]);
            if ray.y >= 0. {
                continue;
            }
            let along = -from.local[1] / ray.y;
            if !(50.0..450.).contains(&along) {
                continue;
            }
            let [ox, _, oz] = from.relative_to(Location::ZERO);
            let cross = (ox + (20. - oz) * ray.x / ray.z).abs();
            let water = colour[2] > 160;
            // Check mixed silhouette pixels along the vertical fence edge
            // against distant bed (along >= 80 m) so `centre_depth` must keep
            // foreground `near` rather than averaging across the discontinuity.
            if along >= 80. && (1.85..=2.15).contains(&cross) {
                edge += 1;
                edge_leaked += usize::from(colour[0] > 160);
            }
            // Exclude the one pixel that can contain both the fence and the sheet.
            if cross < 1.9 {
                dry += 1;
                covered += usize::from(water);
            } else if cross > 2.1 {
                checked += 1;
                lost += usize::from(!water);
                // Leave room for the motion of the fence in the preceding view.
                if cross > 2.5
                    && let Some((before, old)) = &previous
                {
                    let at = from.translated((ray * along).to_array());
                    let Some(p) =
                        project_px(old.view_proj_f64, at.relative_to(old.anchor).into(), SIZE)
                    else {
                        continue;
                    };
                    if p.x >= 0.
                        && p.y >= 0.
                        && let Some(pixel) = before.get_pixel_checked(p.x as u32, p.y as u32)
                    {
                        changed += usize::from(water != (pixel[2] > 160));
                    }
                }
            }
        }
        if let Some(dir) = std::env::var_os("OXEL_WATER_VIEW") {
            image
                .save(std::path::Path::new(&dir).join(format!("sheet-{i}.png")))
                .unwrap();
        }
        previous = Some((image, lens));
    }
    println!(
        "{lost}/{checked} missing, {changed} changed, {covered}/{dry} over the fence, {edge_leaked}/{edge} silhouette depths leaked"
    );
    assert!(
        checked > 20_000 && lost < checked / 100 && changed < checked / 100,
        "lost {lost}/{checked}, changed {changed}"
    );
    assert!(
        dry > 500 && covered == 0,
        "water covered {covered}/{dry} fence pixels"
    );
    assert!(
        edge > 40 && edge_leaked == 0,
        "silhouette depth leaked on {edge_leaked}/{edge} fence-edge pixels"
    );
}

/// A 2-and-2 silhouette beside sky can satisfy `spread^2 <= rise2 <= 4 * spread^2` with zero
/// bend; checking all four sample depths against the estimated plane must reject it and keep
/// foreground `near`, while a genuine tilted plane with wide spread still resolves to `mean`.
#[test]
fn centre_depth_rejects_silhouette_next_to_sky_and_keeps_tilted_plane() {
    let stage = Stage::new();
    let gpu = &stage.gpu;
    let device = &gpu.device;
    let shader = format!(
        "{}\n{}",
        include_str!("../../shaders/centre.wgsl"),
        r#"
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    return vec4f(vec2f(f32(i & 1u), f32(i >> 1u)) * 4. - 1., 0., 1.);
}
@fragment fn fs(@builtin(position) at: vec4f) -> @location(0) vec4f {
    let p = vec2i(at.xy);
    var z = vec4f(0.);
    if p.x == 0 && p.y < 2 {
        // Vertical 2-and-2 split next to sky at p.x == 1.
        z = vec4f(0.0004, 0.0002, 0.0004, 0.0002);
    } else if p.x == 2 && p.y < 2 {
        // Horizontal 2-and-2 split next to sky at p.x == 3.
        z = vec4f(0.0004, 0.0004, 0.0002, 0.0002);
    } else if p.x == 4 && p.y < 2 {
        // Diagonal 2-and-2 split next to sky at p.x == 5.
        z = vec4f(0.0004, 0.0002, 0.0002, 0.0004);
    } else if p.x == 0 && p.y == 2 {
        // 2D skyline T-junction: vertical 2-and-2 split with sky at (1,2) and
        // partial sky at (0,3) whose gradient (-0.0003, -0.00015) aligns with
        // the rotated sample square's edge.
        z = vec4f(0.0004, 0.0002, 0.0004, 0.0002);
    } else if p.x == 0 && p.y == 3 {
        z = vec4f(0.0002, 0.0002, 0.0002, 0.);
    } else if p.x >= 6 && p.y < 2 {
        // Genuine tilted plane with wide spread (far = 0.00019 <= 0.98 * 0.00041):
        // slope = (0.00016, 0.00024) -> rise2 = 8.32e-8, spread = 0.00022.
        let sx = vec4f(-0.125, 0.375, -0.375, 0.125);
        let sy = vec4f(-0.375, -0.125, 0.125, 0.375);
        let c = 0.0003 + 0.00016 * (at.x - 6.5) + 0.00024 * (at.y - 0.5);
        z = c + 0.00016 * sx + 0.00024 * sy;
    }
    return vec4f(centre_depth(z), 0., 0., 1.);
}
"#
    );
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("centre_depth test"),
        source: wgpu::ShaderSource::Wgsl(shader.into()),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("centre_depth test"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::TextureFormat::Rgba32Float.into())],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let extent = wgpu::Extent3d {
        width: 8,
        height: 4,
        depth_or_array_layers: 1,
    };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    let mut cmd = device.create_command_encoder(&Default::default());
    {
        let mut pass = cmd.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline);
        pass.draw(0..3, 0..1);
    }
    let bytes_per_row = 256u32;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(bytes_per_row * extent.height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    cmd.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(extent.height),
            },
        },
        extent,
    );
    gpu.queue.submit([cmd.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let mapped = buf.slice(..).get_mapped_range().unwrap();
    let pixel = |x: usize, y: usize| -> f32 {
        let off = y * bytes_per_row as usize + x * 16;
        f32::from_le_bytes(mapped[off..off + 4].try_into().unwrap())
    };
    for (x, y, label) in [
        (0, 0, "vertical"),
        (2, 0, "horizontal"),
        (4, 0, "diagonal"),
        (0, 2, "skyline T-junction"),
    ] {
        let got = pixel(x, y);
        assert!(
            (got - 0.0004).abs() < 1e-6,
            "{label} 2-and-2 silhouette beside sky must keep foreground 0.0004, got {got:.6}"
        );
    }
    let plane = pixel(6, 0);
    assert!(
        (plane - 0.0003).abs() < 1e-6,
        "genuine tilted plane with wide spread must resolve to centre mean 0.0003, got {plane:.6}"
    );
}

/// Half-resolution water reflections upsample cleanly across a mirrored wall
/// (both calm and flowing/wind-rippled water) and match full-resolution tracing
/// closely when toggled via `water.half_mirrors`.
#[test]
fn half_res_mirrors_match_full_res() {
    let mut stage = pool(1.);
    let mut solids = mark(&stage, 8., [0.2, 1.8], 2.5);
    let camera = view(0.18, 7.);
    stage.world.mesh(camera.target, 1800., 2, &mut stage.mesh);
    let mut previous: Option<[image::RgbaImage; 2]> = None;
    for (label, flow, wind) in [
        ("calm", [0.0f32, 0.0], [0.0, 0.0]),
        ("flowing", [1.8, 0.0], [0.0, 0.0]),
        ("flowing with wind", [1.8, 0.0], [4.0, 0.0]),
    ] {
        let mut full_settings = Settings::default();
        full_settings.falling.wind = wind;
        full_settings.picture.water.half_mirrors = false;
        let mut half_settings = full_settings;
        half_settings.picture.water.half_mirrors = true;
        for v in &mut stage.mesh.vertices {
            v.flow = flow;
        }
        // These test edits bypass the world, which normally tells the GPU what changed.
        stage.mesh.changed.clear();
        stage.mesh.changed.push(0..stage.mesh.vertices.len());
        stage.mesh.revision += 1;
        let (full_img, _) =
            draw_prepared(&mut stage, &camera, SIZE, full_settings, &mut solids, &[]);
        let (half_img, _) =
            draw_prepared(&mut stage, &camera, SIZE, half_settings, &mut solids, &[]);

        let mut diff_sum = 0.0f64;
        let mut count = 0u64;
        let mut red_reflected = 0u64;
        let mut differing = 0u64;
        // Lower half of the frame looks across the pool into the reflected red wall.
        for y in (SIZE[1] / 2)..SIZE[1] {
            for x in 80..(SIZE[0] - 80) {
                let f = full_img.get_pixel(x, y).0;
                let h = half_img.get_pixel(x, y).0;
                let mut px_diff = 0u8;
                for c in 0..3 {
                    let d = f[c].abs_diff(h[c]);
                    px_diff = px_diff.max(d);
                    diff_sum += f64::from(d);
                }
                if px_diff > 0 {
                    differing += 1;
                }
                count += 3;
                if i32::from(h[0]) > i32::from(h[2]) + 20 {
                    red_reflected += 1;
                }
            }
        }
        let mae = diff_sum / count as f64;
        println!(
            "{label} half vs full water reflection MAE={mae:.3}/255, red={red_reflected}, diff_px={differing}"
        );
        assert!(
            red_reflected > 500,
            "{label}: expected reflected red wall in water, got only {red_reflected} red pixels"
        );
        if flow[0] > 0. {
            assert!(
                differing > 100,
                "{label}: expected half-res pass to execute rather than falling back identically everywhere (diff_px={differing})"
            );
        }
        assert!(
            mae < 3.0,
            "{label}: half-resolution water mirrors diverged from full resolution: MAE={mae:.3}/255"
        );
        // Change only the current, then only the wind. Both resolutions must
        // respond to each change even if they happen to agree with each other.
        if let Some([full, half]) = &previous {
            for (quality, a, b) in [("full", full, &full_img), ("half", half, &half_img)] {
                let (change, _) = region_diff(a, b, 80..SIZE[0] - 80, SIZE[1] / 2..SIZE[1]);
                println!("{label}, {quality}: water changed by {change:.3}/255");
                assert!(
                    change > 1.,
                    "{label}, {quality}: water changed by {change:.3}/255"
                );
            }
        }
        previous = Some([full_img, half_img]);
    }
}
