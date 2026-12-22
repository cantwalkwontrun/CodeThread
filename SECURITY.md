# Reporting security issues

Use [GitHub private vulnerability reporting](https://github.com/cantwalkwontrun/CodeThread/security/advisories/new) for suspected security issues. Include the CodeThread version, operating system, expected behaviour, observed impact and a minimal example using synthetic data.

Leave out private repositories, pairing codes, credentials, personal information, production traces and screenshots that reveal sensitive data. Use public issues for ordinary bugs once you have removed sensitive information.

## Handling projects and exports

- Use trusted Git, FFmpeg and editor installations. Review the selected Git host before enabling private access.
- Treat temporary editor connection codes as secrets. Disconnect the editor when finished.
- Inspect scenes and exports before sharing. Recovery folders can contain embedded pictures, project structure and activity information. Resume jobs only from folders you trust.
- For portable builds, use a writable directory you control. Portable settings and recovery copies travel with the Data folder.
- Compare package SHA-256 values with the checksums attached to the same GitHub release. Windows packages for v1.1.0 are unsigned.
