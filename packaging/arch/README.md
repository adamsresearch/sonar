# Arch Packaging

This directory contains a split PKGBUILD for:

- `sonar-cli`, installed as `/usr/bin/sonar`
- `sonar-server`, installed as `/usr/bin/sonar-server`

Before publishing or building from a release tarball:

1. Replace `url` in `PKGBUILD` with the canonical repository URL.
2. Replace `sha256sums=('SKIP')` with the output from `makepkg -g`.
3. Regenerate `.SRCINFO` if publishing to the AUR:

   ```sh
   makepkg --printsrcinfo > .SRCINFO
   ```

After installing `sonar-server`, create `/etc/sonar/server.toml` from:

```text
/usr/share/doc/sonar/server.toml.example
```

Then enable the service:

```sh
systemctl enable --now sonar-server.service
```

For the CLI, create the per-user config at:

```text
${XDG_CONFIG_HOME:-$HOME/.config}/sonar/config.toml
```

using `/usr/share/doc/sonar/cli.toml.example` as a starting point.
