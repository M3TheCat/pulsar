// Bettet assets/pulsar.ico und die Versionsinfo (assets/pulsar.rc) in die .exe ein:
// Icon fuer Explorer, Taskleiste, angeheftete Verknuepfungen und Alt+Tab.
// embed-resource nutzt rc.exe (MSVC) bzw. windres (GNU).

fn main() {
    println!("cargo:rerun-if-changed=assets/pulsar.ico");
    println!("cargo:rerun-if-changed=assets/pulsar.rc");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if let Err(e) = embed_resource::compile("assets/pulsar.rc", embed_resource::NONE).manifest_optional() {
        println!("cargo:warning=Icon nicht eingebettet: {e}");
    }
}
