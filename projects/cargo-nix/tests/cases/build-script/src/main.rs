include!(concat!(env!("OUT_DIR"), "/generated.rs"));

fn main() {
    std::hint::black_box(SOURCE);
    println!(
        "env {} built {} loud {} os {} target {}",
        env!("PROBE_ENV"),
        cfg!(probe_built),
        LOUD,
        OS,
        TARGET,
    );
}
