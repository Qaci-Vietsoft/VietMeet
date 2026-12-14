fn main() {
    std::hint::black_box(vietmeet_client::FakeClient);
    // Take function pointers so the linker must resolve both native stacks.
    std::hint::black_box(livekit::Room::connect as *const ());
    std::hint::black_box(eframe::run_native as *const ());
}
