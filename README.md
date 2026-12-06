# Shizuku Gateway

MCP server (Rust) + Shizuku Relay Android app (Rust). The AI calls MCP tools;
the phone connects out over WebSocket and executes through Shizuku.

```
AI -> MCP server (Render) -> WebSocket -> Shizuku Relay -> Shizuku -> Android
```

Repo: `Pankajpavan5/shizuku-mcp-server` (public; APK download and in-app update
need anonymous access).

Docs: [AGENT.md](AGENT.md) · [FILES.md](FILES.md) · [WORKFLOW.md](WORKFLOW.md) ·
[PROTOCOL.md](docs/PROTOCOL.md)

Build status and releases are on the GitHub Actions and Releases pages.
