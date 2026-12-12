fn main() {
    if std::env::var("TARGET").unwrap() == "wasm32-wasip1" {
        println!("cargo:rustc-link-lib=static=c++");
        println!("cargo:rustc-link-lib=static=c++abi");
    }
}
