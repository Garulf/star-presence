use protox::prost::Message;
use resvg::{tiny_skia, usvg};
use std::{
    env,
    error::Error,
    fs,
    path::{Path, PathBuf},
};

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=proto/telemetry.proto");
    let schema = protox::Compiler::new(["proto"])?
        .open_file("proto/telemetry.proto")?
        .file_descriptor_set();
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("telemetry.bin"), schema.encode_to_vec())?;
    prost_build::Config::new().compile_fds(schema)?;
    build_icon(&out)?;
    Ok(())
}

fn build_icon(out: &Path) -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=assets/icon.svg");
    let tree = usvg::Tree::from_data(&fs::read("assets/icon.svg")?, &usvg::Options::default())?;
    let rgba = |size| {
        let mut pixmap = tiny_skia::Pixmap::new(size, size).unwrap();
        let scale = size as f32 / tree.size().width();
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixmap.as_mut(),
        );
        pixmap
            .pixels()
            .iter()
            .flat_map(|pixel| {
                let p = pixel.demultiply();
                [p.red(), p.green(), p.blue(), p.alpha()]
            })
            .collect::<Vec<_>>()
    };
    fs::write(out.join("tray.rgba"), rgba(32))?;
    if env::var("CARGO_CFG_TARGET_OS")? == "windows" {
        let mut icons = ico::IconDir::new(ico::ResourceType::Icon);
        for size in [16, 24, 32, 48, 64, 256] {
            let image = ico::IconImage::from_rgba_data(size, size, rgba(size));
            icons.add_entry(ico::IconDirEntry::encode(&image)?);
        }
        let icon = out.join("star-presence.ico");
        icons.write(fs::File::create(&icon)?)?;
        winresource::WindowsResource::new()
            .set("FileDescription", "Star Presence")
            .set("ProductName", "Star Presence")
            .set_icon(&icon.to_string_lossy())
            .compile()?;
    }
    Ok(())
}
