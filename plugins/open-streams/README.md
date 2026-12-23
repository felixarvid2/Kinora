# Open Streams, as it comes with Kinora

`plugin.js` and `kinora-plugin.toml` are copies, byte for byte, of the ones in
[kinora-plugins](https://github.com/felixarvid2/kinora-plugins/tree/main/plugins/open-streams),
where the plugin is developed. The app has them inside (`src-tauri/src/plugins.rs`), so that the
Streams page can install the plugin without a download, a folder or a server.

Do not change them here. To take a newer version, from a checkout of kinora-plugins:

```sh
scripts/update-open-streams.sh ../kinora-plugins
```

A new version needs a higher `version` in `kinora-plugin.toml`: only then does Kinora offer it
to those who have the plugin installed.

Taken from commit `80c767bc5261a8750e215992b06a5e0e3444cdbe`.
