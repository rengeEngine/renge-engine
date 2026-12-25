//! Contact sheets of the built-in materials, for judging them by eye:
//! `sheet OUT_FOLDER [SIZE] [name …]`. Without names: `sheet-N.png` with a
//! ball, a flat tile and a two by two repeat of each. With names, their maps.

use renge_materials::{all, make, preview, Maps, Material};

fn save(path: std::path::PathBuf, w: usize, h: usize, px: &[u8]) {
    image::save_buffer(&path, px, w as u32, h as u32, image::ColorType::Rgba8).unwrap_or_else(|e| eprintln!("{}: {e}", path.display()));
}

fn paste(to: &mut [u8], w: usize, x: usize, y: usize, size: usize, from: &[u8]) {
    for row in 0..size {
        for col in 0..size {
            let (s, d) = ((row * size + col) * 4, ((y + row) * w + x + col) * 4);
            let a = from[s + 3] as u32;
            for k in 0..3 {
                to[d + k] = ((from[s + k] as u32 * a + to[d + k] as u32 * (255 - a)) / 255) as u8;
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = std::path::PathBuf::from(args.first().map_or(".", |s| s));
    let size: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(512);
    let names = &args[2.min(args.len())..];
    let list: Vec<&Material> = all().filter(|m| names.is_empty() || names.iter().any(|n| n == m.key)).collect();
    let made: Vec<(&Material, Maps)> = list
        .into_iter()
        .map(|m| {
            let t = std::time::Instant::now();
            let maps = make(m, size);
            println!("{:20} {:6.0} ms", m.key, t.elapsed().as_secs_f32() * 1000.0);
            (m, maps)
        })
        .collect();
    if !names.is_empty() {
        for (m, maps) in &made {
            let flat = |f: &dyn Fn(usize) -> [u8; 4]| (0..size * size).flat_map(f).collect::<Vec<u8>>();
            let four = [
                flat(&|i| { let c = maps.color[i]; [c[0], c[1], c[2], 255] }),
                flat(&|i| { let s = maps.surface[i]; [s[0], s[1], 255, 255] }),
                flat(&|i| [maps.surface[i][2], maps.surface[i][3], maps.color[i][3], 255]),
                preview::draw(m, maps, size, 1.0, false, [1.0; 3]),
            ];
            let w = size * 4;
            let mut sheet = vec![0u8; w * size * 4];
            sheet.chunks_mut(4).for_each(|p| p[3] = 255);
            for (k, px) in four.iter().enumerate() {
                paste(&mut sheet, w, k * size, 0, size, px);
            }
            save(out.join(format!("{}.png", m.key)), w, size, &sheet);
        }
        return;
    }
    let tile = 220;
    let (across, down) = (3, 5);
    for (n, page) in made.chunks(across * down).enumerate() {
        let (w, h) = (across * tile * 3, down * tile);
        let mut sheet = vec![0u8; w * h * 4];
        sheet.chunks_mut(4).for_each(|p| p.copy_from_slice(&[38, 40, 44, 255]));
        for (i, (m, maps)) in page.iter().enumerate() {
            let (x, y) = (i % across * tile * 3, i / across * tile);
            let white = [1.0; 3];
            paste(&mut sheet, w, x, y, tile, &preview::draw(m, maps, tile, 0.6, true, white));
            paste(&mut sheet, w, x + tile, y, tile, &preview::draw(m, maps, tile, 0.5, false, white));
            paste(&mut sheet, w, x + tile * 2, y, tile - 6, &preview::draw(m, maps, tile - 6, 2.0, false, white));
            println!("sheet-{n} row {} col {}: {}", i / across, i % across, m.name);
        }
        save(out.join(format!("sheet-{n}.png")), w, h, &sheet);
    }
}
