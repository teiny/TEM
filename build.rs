use std::{env, error::Error, fs, path::PathBuf};

use image::codecs::ico::{IcoEncoder, IcoFrame};
use resvg::{tiny_skia, usvg};

fn main() -> Result<(), Box<dyn Error>> {
    let source = "assets/brand/tem-compact.svg";
    println!("cargo:rerun-if-changed={source}");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let tree = usvg::Tree::from_data(&fs::read(source)?, &usvg::Options::default())?;
    let render = |size: u32| {
        let scale = size as f32 / tree.size().width();
        let mut pixels = tiny_skia::Pixmap::new(size, size).unwrap();
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixels.as_mut(),
        );
        pixels.encode_png()
    };

    match env::var("CARGO_CFG_TARGET_OS")?.as_str() {
        "windows" => {
            let mut frames = Vec::new();
            for size in [16, 20, 24, 32, 40, 48, 64, 96, 128, 256] {
                frames.push(IcoFrame::with_encoded(
                    render(size)?,
                    size,
                    size,
                    image::ExtendedColorType::Rgba8,
                )?);
            }
            IcoEncoder::new(fs::File::create(out.join("tem.ico"))?).encode_images(&frames)?;

            // GPUI loads the main window class icon from resource ID 1.
            let rc = out.join("tem.rc");
            fs::write(&rc, "1 ICON \"tem.ico\"\n")?;
            embed_resource::compile_for(rc, ["tem"], embed_resource::ParamsIncludeDirs([&out]))
                .manifest_required()
                .expect("embed the TEM application icon");
        }
        "linux" => fs::write(out.join("tem.png"), render(64)?)?,
        "macos" => fs::write(out.join("tem.png"), render(1024)?)?,
        _ => {}
    }
    Ok(())
}
