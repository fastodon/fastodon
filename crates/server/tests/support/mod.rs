//! Helpers shared by the integration suites; each `suite_*.rs` declares `mod support;`.
// A suite uses only some of them.
#![allow(dead_code)]

pub mod admin;
pub mod app;
pub mod corpus;
pub mod db;
pub mod elasticsearch;
pub mod jobs;
pub mod smtp;
pub mod views;
pub mod vite;
