fn main() -> Result<(), Box<dyn std::error::Error>> {
    let protos = [
        "proto/sg/net/v1/ice.proto",
        "proto/sg/net/v1/signaling.proto",
        "proto/sg/net/v1/mesh.proto",
    ];
    for proto in protos {
        println!("cargo:rerun-if-changed={proto}");
    }

    let file_descriptors = protox::compile(protos, ["proto"])?;
    prost_build::compile_fds(file_descriptors)?;
    Ok(())
}
