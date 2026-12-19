fn main() {
    println!("cargo:rerun-if-changed=../assets/brand/app.ico");
    println!("cargo:rerun-if-changed=app.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set("ProductName", "FreeDrive")
            .set("FileDescription", "FreeDrive")
            .set_manifest_file("app.manifest");
        if std::path::Path::new("../assets/brand/app.ico").exists() {
            res.set_icon("../assets/brand/app.ico");
        }
        res.compile().expect("compile FreeDrive Windows resources");
    }
}
