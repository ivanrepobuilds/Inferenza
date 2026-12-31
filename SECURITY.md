# Security and privacy

## Reporting an issue

Please report suspected key disclosure, exposure outside loopback, unintended model or tool execution, interference with another server, and unsafe model or profile handling privately. This project is in beta. No public support window or response deadline has been announced.

Use a private maintainer contact if available. If the repository enables [GitHub private vulnerability reporting](https://docs.github.com/en/code-security/how-tos/report-and-fix-vulnerabilities/report-privately), use its **Report a vulnerability** option. If neither route is available, ask for a private contact without posting technical details.

Include the version or commit, operating system, backend version, device type, steps using synthetic data, expected behavior, observed impact and any safe workaround. Remove tokens, authorization headers, personal paths, conversations and machine identifiers. Avoid uploading dumps, model weights, environment exports or configuration directories.

## Running safely

- Run without elevation from a directory you control. Use trusted engine binaries and accompanying libraries. Check the executable paths, model origin and hashes before loading a model. A local checksum comparison depends on the trustworthiness of the reference hash.
- Keep the runtime on IPv4 loopback. Keep the Ollama, test and persistent-server ports distinct. Avoid tunnels, forwarding, LAN bindings and browser clients from untrusted origins. Local applications can also reach loopback.
- Protect the API key as a password. Keep it out of command lines, logs, screenshots, histories and versioned files. Check [Windows clipboard history and synchronization](https://support.microsoft.com/en-us/windows/apps/using-the-clipboard) before copying it. Treat processes running under your account as trusted. Local inference does not isolate a compromised account.
- Route only the intended model client to the endpoint. Check that unauthenticated inference fails before using sensitive data. Health or readiness responses alone cannot establish that access to inference is restricted.
- Treat generated text and proposed tool calls as untrusted input. Never pipe a response to a shell. Disable agent tools, file access, browser automation, subagents and external providers during local tests. Use a disposable agent home with synthetic prompts.
- Keep driver, paging and registry settings intact. Cancel experiments on sustained memory pressure. Check ownership before stopping a process. A busy port by itself cannot identify the server.

## If a key or conversation may have leaked

Stop the affected Inferenza session, invalidate its key and remove exposed copies from clients and clipboard history, including pinned entries. Restart with fresh credentials. Verify that the previous key fails on an authenticated endpoint and the replacement works. Review client logs and synchronized copies separately. Rotating a key cannot retract previously shared content.
