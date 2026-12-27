fn main() -> Result<(), Box<dyn std::error::Error>> {
    let proto = "proto/identity/v1/identity.proto";
    println!("cargo:rerun-if-changed={proto}");

    let descriptors = protox::compile([proto], ["proto"])?;
    prost_build::Config::new()
        .bytes(["."])
        .compile_fds(descriptors)?;
    Ok(())
}
