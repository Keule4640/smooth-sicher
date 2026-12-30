fn main() {
    let mut r = winresource::WindowsResource::new();
    r.set("ProductName", "Smooth Player").set("FileDescription", "Smooth Player: Equalizer").set("LegalCopyright", "Smooth contributors, GPL-3.0");
    if let Err(e) = r.compile() {
        println!("cargo:warning=no version: {e}");
    }
}
