fn main() {
    // Xcode doesn't always pass shell variables through, so a file works too.
    // The file is ignored by Git.
    let file = "google-ios-client-id.txt";
    println!("cargo:rerun-if-changed={file}");
    println!("cargo:rerun-if-env-changed=GOOGLE_IOS_CLIENT_ID");
    if let Ok(id) = std::fs::read_to_string(file) {
        println!("cargo:rustc-env=GOOGLE_IOS_CLIENT_ID={}", id.trim());
    }
    tauri_build::build()
}
