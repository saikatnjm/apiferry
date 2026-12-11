# Security policy

Apiferry stores API keys, tokens and collections, so security reports matter to us.

## Reporting a vulnerability

Please **do not open a public issue**. Use GitHub's private reporting instead:
**Security tab → Report a vulnerability** on this repository. Include the version, how to reproduce, and the impact.

We aim to confirm a report within 7 days and to ship a fix as fast as its severity needs. You'll be credited in
the release notes unless you prefer otherwise.

## Supported versions

Security fixes go into the latest release. Please update before reporting.

## Scope

The server (`apiferry-server`), the web UI, the desktop apps and the install scripts in this repository.
Issues in third-party dependencies should also be reported upstream; tell us too so we can update.

## Checking downloads

Every release has a `SHA256SUMS` file listing every download. The one-line installers check the file they
download against it and install nothing if it doesn't match. To check a file by hand:
`sha256sum -c SHA256SUMS --ignore-missing` (Linux), `shasum -a 256 <file>` (macOS) or
`Get-FileHash <file>` (Windows).
