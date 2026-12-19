fn main() {
    for file in ["x86.ld", "requests.ld"] {
        println!("cargo:rerun-if-changed={file}");
    }
    println!("cargo:rustc-link-arg=-L{}", env!("CARGO_MANIFEST_DIR"));
    println!("cargo:rustc-link-arg=-Tx86.ld");
}
