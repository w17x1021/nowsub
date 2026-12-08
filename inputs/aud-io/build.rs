fn main() {
    println!("cargo:rerun-if-changed=vendor");
    cc::Build::new()
        .cpp(true)
        .flag_if_supported("/std:c++20")
        .flag_if_supported("-std=c++20")
        .flag_if_supported("/utf-8")
        .define("AUD_IO_STATIC", None)
        .include("vendor")
        .file("vendor/aud_io.cpp")
        .compile("aud_io");
    for library in ["bcrypt", "advapi32", "shell32", "ole32"] {
        println!("cargo:rustc-link-lib={library}");
    }
}
