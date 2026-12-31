// Run through the two installed WebViews, using a disposable library on each runner.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const location = "kinora-stream://v1/org.kinora.open-streams/series/tt1234567/1/1";
const queue = (rank) => ({ kind: "queue", location, rank });

export async function upgradeStep(mode, invoke, until, file) {
  const { version, dataDir } = await invoke("app_info");
  const path = dataDir + "/before-upgrade.db";
  const position = async () => (await invoke("playback_position", { location: file }))?.positionMs;
  const rank = async () => (await invoke("profile_entries")).find(e => e.value.location === location)?.value.rank;
  if (mode === "seed") {
    assert.equal(version, "3.9.0");
    await invoke("create_library", { name: "Before upgrade", kind: "movies" });
    await invoke("save_profile_values", { values: [queue(7)] });
    await invoke("player_open", { location: file });
    await until("old player starts", 40, async () => (await invoke("player_state")).position > 1);
    await invoke("player_command", { command: { type: "seek_to", seconds: 15 } });
    await until("old player seeks", 20, async () => (await invoke("player_state")).position >= 15);
    await invoke("player_command", { command: { type: "stop" } });
    await until("position saved", 30, async () => (await position()) >= 14000);
    await invoke("backup_database", { destination: path });
  } else {
    assert.equal(version, JSON.parse(readFileSync(new URL("../package.json", import.meta.url))).version);
    assert.ok((await invoke("list_libraries")).some(row => row.name === "Before upgrade"));
    assert.ok((await position()) >= 14000);
    assert.equal(await rank(), 7);
    if (mode === "upgrade") {
      await invoke("save_profile_values", { values: [queue(42)] });
      assert.equal(await rank(), 42);
      await invoke("restore_database", { path });
      assert.equal((await invoke("restore_status")).pending, true);
    } else {
      assert.equal(mode, "restored");
      assert.ok((await invoke("restore_status")).previousKeptAt);
    }
  }
  console.log("Upgrade check passed", mode, version);
}
