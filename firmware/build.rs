#[path = "src/stock/mod.rs"]
mod stock;
use stock::*;

/// 载荷用到的原厂函数和落点，交给链接器
fn link(bin: &str, at: u32, room: u32, functions: &[(&str, u32)]) {
    let arg = |a: String| println!("cargo:rustc-link-arg-bin={bin}={a}");
    arg(format!("-T{}/payload.ld", std::env::var("CARGO_MANIFEST_DIR").unwrap()));
    arg("--oformat=binary".into());
    arg(format!("--defsym=PAYLOAD_ADDR={at:#x}"));
    arg(format!("--defsym=PAYLOAD_MAX={room:#x}"));
    for (name, addr) in functions {
        arg(format!("--defsym={name}={:#x}", addr | 1));
    }
}

fn main() {
    println!("cargo:rerun-if-changed=payload.ld");
    println!("cargo:rerun-if-changed=src/stock");
    if std::env::var("CARGO_CFG_TARGET_OS").unwrap() != "none" {
        return;
    }
    {
        use viper_v4_pro::*;
        link("viper-v4-pro", PAYLOAD_ADDR, PAYLOAD_MAX, &[
            ("sensor_write", SENSOR_WRITE),
            ("sensor_read", SENSOR_READ),
            ("sensor_wake", SENSOR_WAKE),
            ("sensor_sleep", SENSOR_SLEEP),
            ("sched_lock", SCHED_LOCK),
            ("sched_unlock", SCHED_UNLOCK),
            ("sem_give", SEM_GIVE),
            ("flash_save", FLASH_SAVE),
            ("flash_flush", FLASH_FLUSH),
            ("stock_mode_a", MODE_ENTRY[0]),
            ("stock_mode_b", MODE_ENTRY[1]),
            ("stock_mode_c", MODE_ENTRY[2]),
            ("stock_mode_d", MODE_ENTRY[3]),
        ]);
    }
    {
        use viper_v3_pro::*;
        link("viper-v3-pro", EDITS.payload, EDITS.room, &[
            ("sensor_write", SENSOR_WRITE),
            ("sensor_read", SENSOR_READ),
            ("stock_command", COMMAND),
            ("finish_a", FINISH[0]),
            ("finish_b", FINISH[1]),
            ("stock_wake", WAKE),
            ("stock_motion_sync", MOTION_SYNC),
            ("stock_select", SELECT),
            ("fast_mode_0", FAST_MODE[0]),
            ("fast_mode_1", FAST_MODE[1]),
            ("fast_mode_2", FAST_MODE[2]),
            ("save_mark", SAVE_MARK),
            ("save_now", SAVE_NOW),
            ("stock_rest", REST),
        ]);
    }
    macro_rules! nrf52 {
        ($($name:literal $stock:ident)*) => { $({
            use $stock::*;
            link($name, EDITS.payload, EDITS.room, &[
                ("sensor_write", SENSOR_WRITE),
                ("sensor_read", SENSOR_READ),
                ("stock_command", COMMAND),
                ("finish_a", FINISH),
                ("stock_wake", WAKE),
                ("stock_select", SELECT),
                ("fast_mode_0", FAST_MODE[0]),
                ("fast_mode_1", FAST_MODE[1]),
                ("save_mark", SAVE_MARK),
                ("save_now", SAVE_NOW),
                ("stock_rest", REST),
            ]);
        })* };
    }
    nrf52!("deathadder-v3-pro" deathadder_v3_pro "viper-v2-pro" viper_v2_pro);
    {
        use deathadder_v2_pro::*;
        link("deathadder-v2-pro", EDITS.payload, EDITS.room, &[
            ("sensor_write", SENSOR_WRITE),
            ("sensor_read", SENSOR_READ),
            ("stock_command", COMMAND),
            ("stock_select", SELECT),
            ("normal_mode", NORMAL_MODE),
            ("fast_mode", FAST_MODE),
            ("stock_rest", REST),
            ("stock_wake", WAKE),
            ("save_mark", SAVE_MARK),
            ("save_now", SAVE_NOW),
        ]);
    }
    {
        use deathadder_v4_pro::*;
        link("deathadder-v4-pro", EDITS.payload, EDITS.room, &[
            ("sensor_write", SENSOR_WRITE),
            ("sensor_read", SENSOR_READ),
            ("mutex_lock", MUTEX_LOCK),
            ("mutex_unlock", MUTEX_UNLOCK),
            ("stock_command", COMMAND),
            ("finish_a", FINISH[0]),
            ("finish_b", FINISH[1]),
            ("stock_select", SELECT),
            ("fast_mode_0", FAST_MODE[0]),
            ("fast_mode_1", FAST_MODE[1]),
            ("fast_mode_2", FAST_MODE[2]),
            ("save_mark", SAVE_MARK),
            ("save_now", SAVE_NOW),
            ("stock_rest", REST),
        ]);
    }
}
