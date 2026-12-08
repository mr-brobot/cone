fn main() -> Result<(), Box<dyn std::error::Error>> {
    let descriptor = std::path::PathBuf::from(std::env::var("OUT_DIR")?).join("cone.bin");

    tonic_prost_build::configure()
        .build_client(true)
        .build_server(true)
        .compile_well_known_types(true)
        .extern_path(".google.protobuf", "::pbjson_types")
        .file_descriptor_set_path(&descriptor)
        .compile_protos(&["proto/cone/v1/controller.proto"], &["proto"])?;

    pbjson_build::Builder::new()
        .register_descriptors(&std::fs::read(descriptor)?)?
        .build(&[".cone.v1"])?;

    Ok(())
}
