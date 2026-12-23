//! Generates the foreign-language side of the bindings; see `scripts/build-android.sh`.

fn main() {
    uniffi::uniffi_bindgen_main()
}
