const { execFileSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");

async function publish() {
  const root = process.env.STATE_PUBLISHER;
  if (!root) return;
  const snapshot = execFileSync(
    "python3",
    ["-I", path.join(__dirname, "cache.py"), "export"],
    { encoding: "utf8", timeout: 120_000 },
  ).trim();
  if (!snapshot) {
    console.log("No decisions to publish.");
    return;
  }
  // Keep the install outside the checkout and the shared action directory.
  const install = fs.mkdtempSync(path.join(root, "toolkit-"));
  for (const file of ["package.json", "package-lock.json"]) {
    fs.copyFileSync(path.join(__dirname, file), path.join(install, file));
  }
  execFileSync("npm", ["ci", "--ignore-scripts", "--no-fund", "--no-audit"], {
    cwd: install,
    timeout: 120_000,
    stdio: "inherit",
    env: { PATH: process.env.PATH, HOME: install },
  });
  const { DefaultArtifactClient } = await import(
    require("node:url").pathToFileURL(
      path.join(install, "node_modules/@actions/artifact/lib/artifact.js"),
    ).href
  );
  const client = new DefaultArtifactClient();
  await client.uploadArtifact(process.env.STATE_NAME, [snapshot], root, {
    retentionDays: 1,
  });
}

publish().catch((error) => {
  console.error("Snapshot publication failed:", error.message);
  process.exitCode = 1;
});
