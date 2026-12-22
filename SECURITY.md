# Security and privacy

FolioDelta 0.2 is a local reader, not a sandbox for arbitrary programs. Treat the reader, your content publisher and the machine on which you read as separate trust decisions.

- **Archive reading is local.** The UI binds to IPv4 loopback; keep the terminal open while reading. The reader reconstructs a restricted view instead of executing archived scripts or loading remote images. Do not proxy this service onto a network, a shared machine or a public tunnel; localhost is not an authentication boundary between processes on the same device.
- **A checksum is not a publisher identity.** Obtain the SHA-256 of the offer or patch independently from the publisher you trust. A checksum served beside a replaced download is not an independent trust anchor. The CLI downloads only on explicit `fetch`; successful download does not install. Release ZIP checksums likewise help detect a bad transfer, not prove who produced a release. Binaries are not code-signed.
- **Keep a private state directory** and the unchanged base archive. The search index contains readable book text. Do not point the launcher at a shared or world-writable state directory. Back up the whole closed state directory and the base ZIM separately before a major upgrade.
- **Be conservative with unfamiliar archives.** Parser and allocation limits reject some otherwise valid files. The renderer and test suite do not prove all malformed or hostile files harmless. Do not use the software for high-assurance isolation.
- Install is transactional for the state database; this does not protect against disk failure, corruption of the base archive or a lost backup. See [architecture](docs/ARCHITECTURE.md) and [release checks](docs/RELEASE-CHECKS.md).

The [dependency advisory gate and known limitations](docs/ADVISORIES.md) records what was scanned and which results remain open. The lockfile check is not a security certification.

## Reporting a concern

If this repository's **Security → Report a vulnerability** button is enabled, use it to reach the maintainers privately. It is not necessarily enabled on a new repository. Otherwise ask a maintainer to arrange a private channel, without posting details publicly. Include the version, OS/architecture, impact and a non-sensitive description. Do not attach private ZIMs, state databases, tokens, home-directory paths or credentials. Ordinary bugs belong in Issues. No response-time guarantee is offered.

For maintainers: [GitHub's guidance on private vulnerability reporting](https://docs.github.com/en/code-security/security-advisories/guidance-on-reporting-and-writing-information-about-vulnerabilities/privately-reporting-a-security-vulnerability).
