fn main() {
    let current = "assets/app-icon/motioncraft-512.png";
    let legacy = "assets/app-icon/kineticcraft-512.png";
    println!("cargo:rerun-if-changed=assets/app-icon");
    let icon = if std::path::Path::new(current).is_file() {
        current
    } else {
        println!("cargo:warning=Missing {current}, using {legacy}");
        legacy
    };
    println!("cargo:rustc-env=MOTIONCRAFT_ICON={icon}");
}
