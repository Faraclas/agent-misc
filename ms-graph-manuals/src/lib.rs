//! Generate utcp HTTP manuals for Microsoft Graph v1.0 from Microsoft's OpenAPI description.

pub mod cli;
pub mod config;
pub mod generate;
pub mod http;
pub mod openapi;
pub mod search_test;
pub mod source;
pub mod text;
pub mod utcp;

#[cfg(test)]
mod tests;
