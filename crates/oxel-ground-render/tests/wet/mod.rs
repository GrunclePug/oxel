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
        finish: "fn style_finish(uv:vec2f)->vec3f { return behind_at(uv); }".into(),
        ..Style::natural()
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
        ..Style::natural()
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

fn pool(depth: f64) -> Stage {
    let mut stage = Stage::new();
    stage.world = Domain::new_empty(move |_: [f64; 2]| Column {
        height: -depth,
        water_level: Some(0.),
        ..Default::default()
    });
    stage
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
        finish: "fn style_finish(uv:vec2f)->vec3f {return behind_at(uv);}".into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, marker, &mut ())
        .unwrap();
    let mut solids = Solids::default();
    let verts =
        [(-0.45, -0.65), (0.45, -0.65), (0.45, -0.4), (-0.45, -0.4)].map(|(x, y)| SolidVertex {
            position: [x, y, 0.],
            normal: [0., 0., -1.],
            colour: [1., 0., 0.],
            rough: 1.,
            ..Default::default()
        });
    let shape = solids.shape(&stage.gpu, &verts, &[0, 1, 2, 0, 2, 3]);
    solids.restyle(&stage.renderer.kit(&stage.gpu)).unwrap();
    solids.show([Part {
        key: 1,
        shape,
        at: Location::ZERO,
        turn: [0., 0., 0., 1.],
    }]);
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

/// At eye level over a horizontal mirror the sky and its image have
/// opposite elevations. Isolating opacity makes a missed cloud visible
/// even under lighting where it has the same colour as the sky.
#[test]
fn water_and_paint_mirror_the_clouds_overhead() {
    let mut stage = pool(1.);
    let chart = Style {
        sky:"fn style_sky(ray:vec3f)->vec3f {return vec3f(0.);}".into(),
        clouds:"fn style_clouds(ray:vec3f,clear:vec3f,cloud:vec4f)->vec3f {return vec3f(1.-cloud.a);}".into(),
        air:"fn style_air(p:vec3f,c:vec3f)->vec3f {return c;}".into(),
        // Compare the two directions at exactly opposite elevations,
        // with no land, Fresnel term or screen-space object in the way.
        finish:"fn style_finish(uv:vec2f)->vec3f {
            if uv.y<0.5 { return behind_at(uv); }
            let way=normalize(unproject(uv,0.001)-frame.eye.xyz);
            let ray=reflect(way,vec3f(0.,1.,0.));
            let p=frame.eye.xyz-way/way.y;
            return vec3f(sky_mirrored(p,ray).r, sky_smeared(p,ray,0.02).r, sky_smeared(p,ray,0.12).r);
        }".into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .unwrap();
    stage.world.set_weather(0., 15., false);
    let mut error = [0.; 3];
    let mut energy = [0.; 4];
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
                total += a[0];
                count += 1.;
            }
        }
    }
    let error = error.map(|x| x / count);
    let energy = energy.map(|x| x / count);
    let cover = total / count;
    println!("cover {cover:.3}, error {error:.3?}, detail {energy:.3?}");
    assert!(cover > 0.04 && cover < 0.96 && energy[0] > 0.01);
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
    // Move the eye in the time it takes to refresh the sky, across
    // general frame times and a wrap of the first row. Compare the
    // moving image with a full fresh march at the same place.
    let mut camera = Orbit {
        target: Location::new(0., 1., 0.),
        yaw: 0.4,
        ..view(0., 5.)
    };
    let mut pictures = Vec::new();
    for i in 0..=8 {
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
    let chart = Style {
        light:"fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {return vec3f(0.);}".into(),
        water:"fn style_water(w:Water)->vec3f {
            let r=water_ripples(w);
            return vec3f(100.*(length(w.n.xz)+length(r.slope)),100.*(r.hidden+w.geo_var),1.);
        }".into(),
        air:"fn style_air(p:vec3f,c:vec3f)->vec3f {return c;}".into(),
        finish:"fn style_finish(uv:vec2f)->vec3f {return behind_at(uv);}".into(),
        ..Style::natural()
    };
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
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f {return c;}".into(),
        sky: "fn style_sky(ray:vec3f)->vec3f {return vec3f(0.,0.,1.);}".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f {return behind_at(uv);}".into(),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, chart, &mut ())
        .unwrap();
    let height = |x: f64, z: f64| 0.23 + 0.03 * x - 0.13 * z;
    let verts = [(-2., -1.2), (-2., 1.2), (2., 1.2), (2., -1.2)].map(|(x, z)| SolidVertex {
        position: [x as f32, height(x, z) as f32, z as f32],
        normal: [0.03, -1., -0.13],
        colour: [1., 0., 0.],
        rough: 1.,
        ..Default::default()
    });
    let mut solids = Solids::default();
    let shape = solids.shape(&stage.gpu, &verts, &[0, 2, 1, 0, 3, 2]);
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
        println!("pitch {pitch}, missed {missed}/{n}");
        assert!(
            missed * 100 < n,
            "pitch {pitch}: sky in {missed} of {n} samples"
        );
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
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f {return c;}".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f {return behind_at(uv);}".into(),
        ..Style::natural()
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
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f {return c;}".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f {return behind_at(uv);}".into(),
        ..Style::natural()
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
