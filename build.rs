use std::{env, path::PathBuf, process::Command};

fn main() {
    let script = "assets/YeogiPen.rc";
    println!("cargo:rerun-if-changed={script}");
    println!("cargo:rerun-if-changed=assets/YeogiPen.ico");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let (mut command, resource) = if env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc" {
        println!("cargo:rerun-if-env-changed=RC");
        let mut rc = Command::new(env::var_os("RC").unwrap_or_else(|| "rc.exe".into()));
        let res = out.join("YeogiPen.res");
        rc.args(["/nologo", "/fo"]).arg(&res).arg(script);
        (rc, res)
    } else {
        println!("cargo:rerun-if-env-changed=WINDRES");
        let mut rc = Command::new(env::var_os("WINDRES").unwrap_or_else(|| "windres".into()));
        let obj = out.join("YeogiPen.o");
        rc.args(["-O", "coff", "-i", script, "-o"]).arg(&obj);
        (rc, obj)
    };
    let status = command
        .status()
        .unwrap_or_else(|e| panic!("{command:?}: {e}"));
    assert!(status.success(), "Could not compile {script}");
    println!("cargo:rustc-link-arg={}", resource.display());
}
