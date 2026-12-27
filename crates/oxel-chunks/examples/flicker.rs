//! A moving orthographic camera over one full-resolution checkerboard.
//! Compare linear luminance with ray-integrated area coverage. Flicker is
//! RMS change in that error, so motion in the reference is not penalised.
use oxel_chunks::ray_history::{History, Reprojection, Sample};
use oxel_chunks::{Address, ColumnSample, RayBrick, RayScene};

const W: u32 = 24;
const H: u32 = 12;
const PICTURES: u32 = 64;
const PAN: f32 = 0.25;
const FOOTPRINT: f32 = 3.25;
const REF: u32 = 8;

fn main() {
    let mut scene = RayScene::new(Address::flat(8, [0; 3]), 1.0, 1);
    for x in 0..9 {
        for y in 0..3 {
            // A wider stripe gives a visible low frequency signal too.
            let board = RayBrick::columns(|i, j| ColumnSample {
                material: 1 + ((i + j) & 1) as u8 + 2 * u8::from(i >= 8),
                height: 8.0,
                water: 0.0,
            });
            scene.insert(Address::flat(8, [x, y, 0]), board);
        }
    }
    let view = scene.snapshot();
    let mut history = History::new(W, H);
    let mut previous = vec![[0.0; 3]; (W * H) as usize];
    let mut levels = vec![[0.0; 3]; previous.len()];
    let mut error = [0.0_f64; 3];
    let mut flicker = [0.0_f64; 3];
    for picture in 0..PICTURES {
        let pixels = history.draw(|x, y, shift| {
            let ray = |[dx, dy]: [f32; 2]| {
                let u = (x as f32 + 0.5 + dx + picture as f32 * PAN) * FOOTPRINT;
                let v = (y as f32 + 0.5 + dy) * FOOTPRINT;
                let hit = view
                    .ray([u, v, 1008.0], [0.0, 0.0, -1.0], 0.0, 1100.0)
                    .hit
                    .expect("ray missed the plane");
                assert_eq!(hit.distance, 1000.0);
                assert_eq!(hit.step, 1);
                [0.0, 0.7, 0.3, 1.0][usize::from(hit.material - 1)]
            };
            let sub = |i: u32| (i as f32 + 0.5) / REF as f32 - 0.5;
            let mut truth = 0.0;
            for i in 0..REF {
                for j in 0..REF {
                    truth += ray([sub(i), sub(j)]);
                }
            }
            let light = ray(shift);
            levels[(y * W + x) as usize] = [truth / (REF * REF) as f32, ray([0.0; 2]), light];
            Sample {
                rgb: [light; 3],
                surface: 1,
                depth: 1000.0,
                previous: (picture > 0).then_some(Reprojection {
                    motion: [-PAN, 0.0],
                    depth: 1000.0,
                    tolerance: 0.01,
                }),
            }
        });
        for (i, pixel) in pixels.iter().enumerate() {
            let [truth, raw, shifted] = levels[i];
            for (k, value) in [raw, shifted, pixel.rgb[0]].into_iter().enumerate() {
                let residual = f64::from(value - truth);
                let delta = residual - previous[i][k];
                error[k] += residual * residual;
                if picture > 0 {
                    flicker[k] += delta * delta;
                }
                previous[i][k] = residual;
            }
        }
    }
    println!("{W}x{H}, {PICTURES} pictures from cold, pan {PAN} px/picture, 1000 m depth");
    println!("{FOOTPRINT} m/px, 1 m cells, {REF}x{REF} reference, unit linear luminance");
    for (k, name) in ["centre", "jitter", "jitter+gather"]
        .into_iter()
        .enumerate()
    {
        let rmse = (error[k] / f64::from(W * H * PICTURES)).sqrt();
        let shimmer = (flicker[k] / f64::from(W * H * (PICTURES - 1))).sqrt();
        println!("{name:14} RMSE {rmse:.5}  flicker RMS {shimmer:.5}");
    }
    assert!(error[2] < error[0] && flicker[2] < flicker[0]);
}
