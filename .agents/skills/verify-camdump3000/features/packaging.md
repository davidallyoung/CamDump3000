# Build and package

Run [the native suite](../SKILL.md#drive) from a clean checkout on both hosts. Use Git Bash on Windows. A clean build must work without any ignored toolchain, private configuration or existing app.

- On macOS inspect the fresh path printed by the runner. Compare the display name, short version, executable and removable-volume description in the packaged plist with the window title, Cargo version and README. Confirm `codesign --verify --strict` passes on that bundle. Signing with `-` is local ad hoc signing.
- On Windows check the release executable under the Cargo target directory. For installer or UI changes launch that build in the [isolated account](../SKILL.md#launch) and check title, startup defaults and exit after verification.
- For distribution, review [publication checks](../../../../docs/publication.md). Keep outputs local unless distribution is requested. Do not attach local binaries as PR evidence.

Quit the test app. Retain the build path and result with the run notes. Do not replace existing versioned builds.
