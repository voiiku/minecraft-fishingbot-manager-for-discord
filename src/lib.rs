pub mod discord;
pub mod runtime;
pub mod text;
pub(crate) use text::text;

#[cfg(test)]
#[path = "../tests/common/unit_support.rs"]
mod test_support;
