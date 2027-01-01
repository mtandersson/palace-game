# Build Palace for Flathub

This manifest builds a published tag inside the Freedesktop SDK. The GitHub
Release bundle still uses `packaging/flatpak.sh`. Both packages use the same
application ID, X11 permissions and offline desktop features.

## Test a submission

Install Flatpak, flatpak-builder and AppStream. From this directory, run the
following commands. The first step adds the Flathub remote for your user.
The build downloads the SDK, the Rust extension and the pinned sources before
compiling offline. The exported repository stays in a temporary directory.

```sh
flatpak remote-add --user --if-not-exists flathub https://flathub.org/repo/flathub.flatpakrepo
appstreamcli validate --no-net io.github.mtandersson.Palace.metainfo.xml
work=$(mktemp -d)
flatpak-builder --user --install-deps-from=flathub --disable-rofiles-fuse \
  --state-dir="$work/state" --repo="$work/repo" "$work/build" io.github.mtandersson.Palace.yml
flatpak build "$work/build" /app/bin/palace
```

The Flathub workflow checks metadata and builds the pinned release when
this directory or the workflow changes. It does not publish an application.
After merging, check the screenshot URLs with online validation before
[opening a submission](https://github.com/flathub/flathub/blob/master/CONTRIBUTING.md).
Copy the manifest, metainfo and cargo-sources.json to the submission root.
The screenshots are served from Palace's main branch.

## Update the release

1. Fetch the published tag. Set both `tag` and `commit` in the manifest.
   Use `git rev-parse 'v0.3.1^{commit}'` with the new tag to resolve the commit.
2. Regenerate the offline sources from that tag with
   [flatpak-cargo-generator](https://github.com/flatpak/flatpak-builder-tools/tree/master/cargo).
   From this directory, replace the example tag and generator path below.

   ```sh
   work=$(mktemp -d)
   git show v0.3.1:Cargo.lock > "$work/Cargo.lock"
   uv run /path/to/flatpak-cargo-generator.py "$work/Cargo.lock" -o cargo-sources.json
   ```

3. Prepend the version and release date to the metainfo release history.
   Refresh screenshots and their dimensions if the interface changed.
4. Repeat the test build and start a game. Once Palace is listed, submit
   the updated packaging files to its dedicated Flathub repository.
