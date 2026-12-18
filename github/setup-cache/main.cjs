const { execFileSync } = require("node:child_process");
const path = require("node:path");

execFileSync("python3", ["-I", path.join(__dirname, "cache.py"), "setup"], {
  stdio: "inherit",
  timeout: 180_000,
});
