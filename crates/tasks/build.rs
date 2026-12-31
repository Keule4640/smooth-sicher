fn main() {
    println!("cargo:rerun-if-changed=res");
    let mut r = winresource::WindowsResource::new();
    r.set_icon("res/tasks.ico")
        .set_manifest_file("res/tasks.manifest")
        .set("ProductName", "Smooth Task Manager")
        .set("FileDescription", "Smooth Task Manager")
        .set("LegalCopyright", "Smooth contributors, GPL-3.0");
    // Only for the program: another one that contains the library has its own icon and manifest.
    if let Err(e) = r.compile_for("smooth-tasks") {
        println!("cargo:warning=no icon: {e}");
    }
}
