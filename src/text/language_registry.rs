macro_rules! for_each_language {
    ($callback:ident) => {
        [
            $callback!(English, "ENGLISH", "en_us.toml", default),
        ]
    };
}
