//! Lets the Rust workspace build before the dashboard does.

fn main() {
    let dist = std::path::Path::new("../../apps/dashboard/dist");
    println!("cargo:rerun-if-changed={}", dist.display());
    if !dist.join("index.html").exists() {
        let page = "<!doctype html><title>NEXUS OS</title><p>The dashboard was not built. Run <code>npm ci && npm run build</code> in <code>apps/dashboard</code>, then build again.</p>";
        std::fs::create_dir_all(dist).expect("create the dashboard folder");
        std::fs::write(dist.join("index.html"), page).expect("write the placeholder page");
    }
}
