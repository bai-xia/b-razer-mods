include!("src/stock.rs");

fn main() {
    println!("cargo:rerun-if-changed=payload.ld");
    println!("cargo:rerun-if-changed=src/stock.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").unwrap() != "none" {
        return;
    }
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo:rustc-link-arg-bins=-T{dir}/payload.ld");
    println!("cargo:rustc-link-arg-bins=--oformat=binary");
    for (name, addr) in [
        ("sensor_write", SENSOR_WRITE | 1),
        ("sensor_read", SENSOR_READ | 1),
        ("sensor_wake", SENSOR_WAKE | 1),
        ("sensor_sleep", SENSOR_SLEEP | 1),
        ("sched_lock", SCHED_LOCK | 1),
        ("sched_unlock", SCHED_UNLOCK | 1),
        ("sem_give", SEM_GIVE | 1),
        ("flash_save", FLASH_SAVE | 1),
        ("flash_flush", FLASH_FLUSH | 1),
        ("stock_mode_a", MODE_ENTRY[0] | 1),
        ("stock_mode_b", MODE_ENTRY[1] | 1),
        ("stock_mode_c", MODE_ENTRY[2] | 1),
        ("stock_mode_d", MODE_ENTRY[3] | 1),
        ("PAYLOAD_ADDR", PAYLOAD_ADDR),
        ("PAYLOAD_MAX", PAYLOAD_MAX),
    ] {
        println!("cargo:rustc-link-arg-bins=--defsym={name}={addr:#x}");
    }
}
