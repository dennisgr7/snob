//! What snob keeps for AI agents and of them: the MCP server's settings, its
//! key and a client's configuration (`mcp_server`), and every act an agent
//! asked for, with the checks made before its yes (`mcp_acts`).
//!
//! **What belongs here** is about agents alone; what they run is the use
//! cases every front runs.

pub mod mcp_acts;
pub mod mcp_server;
