fn main() -> Result<(), Box<dyn std::error::Error>> {
    let proto = "proto/mesh/v1/mesh.proto";
    println!("cargo:rerun-if-changed={proto}");

    let descriptors = protox::compile([proto], ["proto"])?;
    prost_build::Config::new()
        .bytes(["."])
        .compile_fds(descriptors)?;
    Ok(())
}
