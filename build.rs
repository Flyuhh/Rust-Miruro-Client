fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=packaging/windows.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/icon.ico")
            .set_manifest_file("packaging/windows.manifest")
            .set("ProductName", "Miruro")
            .set("FileDescription", "Miruro (unofficial client)")
            .compile()
            .expect("could not embed the icon");
    }
}
