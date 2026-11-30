fn main() {
    // The major version of libavutil, which ffmpeg-sys-next links.
    let version = unsafe { ffmpeg_sys_next::avutil_version() };

    println!("avutil {}", version >> 16);
}
