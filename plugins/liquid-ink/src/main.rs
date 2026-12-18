fn main() -> std::io::Result<()> {
    reader_signature_plugin::serve(reader_liquid_ink::brush, reader_liquid_ink::render)
}
