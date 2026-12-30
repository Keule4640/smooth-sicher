fn main() {
    println!("cargo:rerun-if-changed=res");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("res/player.ico")
        .set_manifest_file("res/player.manifest")
        .set("ProductName", "Smooth Player")
        .set("FileDescription", "Smooth Player")
        .set("LegalCopyright", "Smooth contributors, GPL-3.0");
    // Only for the program: another one that contains the library has its own icon and manifest.
    if let Err(e) = r.compile_for("smooth-player") {
        println!("cargo:warning=no icon: {e}");
    }
}
