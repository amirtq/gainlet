fn main() {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let plist = format!("{manifest}/packaging/Info.plist");
    println!("cargo:rerun-if-changed=packaging/Info.plist");
    println!("cargo:rustc-link-arg=-sectcreate");
    println!("cargo:rustc-link-arg=__TEXT");
    println!("cargo:rustc-link-arg=__info_plist");
    println!("cargo:rustc-link-arg={plist}");
}
