fn main() -> Result<(), Box<dyn std::error::Error>> {
    let proto = "proto/signaling/v1/signaling.proto";
    println!("cargo:rerun-if-changed={proto}");

    let descriptors = protox::compile([proto], ["proto"])?;
    prost_build::Config::new()
        .bytes(["."])
        .compile_fds(descriptors)?;
    Ok(())
}
