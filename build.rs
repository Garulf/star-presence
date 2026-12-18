use protox::prost::Message;
use std::{env, error::Error, fs, path::PathBuf};

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=proto/telemetry.proto");
    let schema = protox::Compiler::new(["proto"])?
        .open_file("proto/telemetry.proto")?
        .file_descriptor_set();
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("telemetry.bin"), schema.encode_to_vec())?;
    prost_build::Config::new().compile_fds(schema)?;
    Ok(())
}
