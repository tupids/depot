fn main() {
    println!(
        "macro {} shared {} build-script {}",
        macros::host_side!(),
        shared::side(),
        env!("BUILD_SCRIPT_SAW"),
    );
}
