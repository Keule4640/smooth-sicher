//! Gives the program its icon, its manifest and what Explorer says about it.
fn main() {
    println!("cargo:rerun-if-changed=res");
    println!("cargo:rerun-if-changed=../player/res");
    println!("cargo:rerun-if-changed=../tasks/res");
    // The equalizer of the player is a library that has to be built before; it travels inside the program.
    println!("cargo:rerun-if-env-changed=SMOOTH_KLANG");
    let klang = std::env::var("SMOOTH_KLANG").ok().map(|p| {
        println!("cargo:rerun-if-changed={p}");
        std::fs::read(&p).unwrap_or_else(|e| panic!("{p}: {e}"))
    });
    std::fs::write(std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("klang.dll"), klang.unwrap_or_default()).unwrap();
    let mut r = winresource::WindowsResource::new();
    r.set_icon("res/smooth.ico")
        .set_icon_with_id("../player/res/player.ico", "2")
        .set_icon_with_id("../tasks/res/tasks.ico", "3")
        .set_manifest_file("res/smooth.manifest")
        .set("ProductName", "Smooth")
        .set("FileDescription", "Smooth (modified build)")
        .set("LegalCopyright", "Smooth contributors, GPL-3.0");
    if let Err(e) = r.compile() {
        // The program works without it, for those who build without the resource compiler.
        println!("cargo:warning=no icon: {e}");
    }
}
