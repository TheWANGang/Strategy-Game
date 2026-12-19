fn main() -> Result<(), Box<dyn std::error::Error>> {
    let proto = "proto/sg/net/v1/transport.proto";
    println!("cargo:rerun-if-changed={proto}");

    let file_descriptors = protox::compile([proto], ["proto"])?;
    prost_build::compile_fds(file_descriptors)?;
    Ok(())
}
