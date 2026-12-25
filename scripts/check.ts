// Local results are reusable only for the same inputs. CI always executes every check.
import { mkdir, rename } from "node:fs/promises";

const cacheDir = "target/check-cache";
const cacheFile = `${cacheDir}/results.json`;
const day = 24 * 60 * 60 * 1000;
const env = Bun.env;
type Result = { key: string; passedAt: number };
type Results = Record<string, Result>;

function hash(value: string | Uint8Array) {
  return new Bun.CryptoHasher("sha256").update(value).digest("hex");
}

async function output(cmd: string[]) {
  const proc = Bun.spawn(cmd, { stdout: "pipe", stderr: "inherit" });
  const text = await new Response(proc.stdout).text();
  if (await proc.exited) throw new Error(cmd.join(" "));
  return text;
}

async function versions() {
  const commands = [
    ["rustc", "-vV"],
    ["cargo", "-Vv"],
    ["rustfmt", "--version"],
    ["clippy-driver", "--version"],
    ["rustdoc", "-Vv"],
    ["actionlint", "-version"],
    ["shellcheck", "--version"],
    ["cargo-audit", "--version"],
    ["cargo-deny", "--version"],
    ["cargo-machete", "--version"],
    ["./scripts/coverage.sh", "--tool-version"],
  ];
  return hash(
    JSON.stringify([Bun.version, await Promise.all(commands.map(output))]),
  );
}

async function snapshot(tools: string) {
  const paths = (
    await output([
      "git",
      "ls-files",
      "-z",
      "--cached",
      "--others",
      "--exclude-standard",
      "--",
      ".",
      ":!.agents",
    ])
  )
    .split("\0")
    .filter(Boolean);
  const home = env.CARGO_HOME ?? `${env.HOME}/.cargo`;
  paths.push(`${home}/config`, `${home}/config.toml`);
  const files = new Map<string, string>();
  for (const path of paths.sort()) {
    if (path === "bench_history.jsonl") continue;
    const file = Bun.file(path);
    if (await file.exists()) files.set(path, hash(await file.bytes()));
  }
  const config = Object.keys(env)
    .filter((k) =>
      /^(CARGO|RUST|LLVM|ZSTD|CC|CXX|AR|CFLAGS|HOST$|PORT$|COVERAGE_DIR$)/.test(
        k,
      ),
    )
    .sort()
    .map((k) => [k, env[k]]);
  const archive = env.CEP3_PATH;
  let archiveHash;
  if (archive) {
    const digest = new Bun.CryptoHasher("sha256");
    for await (const chunk of Bun.file(archive).stream()) digest.update(chunk);
    archiveHash = digest.digest("hex");
  }
  // build.rs embeds the row file timestamp in API responses.
  files.set(
    "data/rows.zst:mtime",
    String(Bun.file("data/rows.zst").lastModified),
  );
  return keysFor(files, [tools, config], archiveHash);
}

export function keysFor(
  files: Map<string, string>,
  context: unknown,
  archiveHash?: string,
) {
  const base = [
    context,
    files.get(".gitignore"),
    files.get("scripts/check.ts"),
    files.get("mise.toml"),
  ];
  const group = (pattern: RegExp) =>
    [...files].filter(([path]) => pattern.test(path));
  const manifests = group(
    /(^|\/)Cargo\.(toml|lock)$|(^|\/)\.cargo\/config(\.toml)?$|^rust-toolchain/,
  );
  const data = group(/^data\//);
  const code = group(/^(src|crates|tests|examples|benches)\/|^[^/]+\.rs$/);
  const rust = [manifests, data, code];
  const key = (...parts: unknown[]) => hash(JSON.stringify([base, ...parts]));
  return {
    fast: key(
      rust,
      group(
        /\.sh$|^scripts\/check\.test\.ts$|^\.github\/|rustfmt|clippy|actionlint|shellcheck/,
      ),
    ),
    docs: key(rust, group(/\.md$/)),
    cli: key(
      manifests,
      data,
      code.filter(
        ([path]) =>
          !path.startsWith("crates/cep-http/") &&
          path !== "tests/server_tests.rs",
      ),
    ),
    coverage: key(rust, files.get("scripts/coverage.sh")),
    data: key(
      manifests,
      data,
      group(
        /^(crates\/cep-core|examples)\/|^scripts\/(generate_bitmap\.ts|check-data\.sh)$/,
      ),
      archiveHash,
    ),
    security: key(
      manifests,
      code,
      group(/^deny\.toml$|^scripts\/(check-security|audit)\.sh$/),
    ),
  };
}

type Stage = keyof ReturnType<typeof keysFor>;
const task = (name: string) => ["mise", "run", name];
const commands: Record<Stage, string[]> = {
  fast: task("check-fast"),
  docs: task("check-docs"),
  cli: [
    "cargo",
    "test",
    "--locked",
    "-p",
    "cep",
    "--no-default-features",
    "--tests",
  ],
  coverage: task("coverage"),
  data: task("check-data"),
  security: task("check-security"),
};

export function reusable(
  result: Result | undefined,
  key: string,
  ttl = Infinity,
) {
  if (!result || result.key !== key) return false;
  const age = Date.now() - result.passedAt;
  return age >= 0 && age < ttl;
}

async function main() {
  const full = Boolean(env.CI) || Bun.argv.includes("--full");
  const tools = await versions();
  const keys = await snapshot(tools);
  const previous = full
    ? null
    : await Bun.file(cacheFile)
        .json()
        .catch(() => null);
  const cached: Results =
    previous && typeof previous === "object" && !Array.isArray(previous)
      ? previous
      : {};
  const needed = (Object.keys(commands) as Stage[]).filter(
    (stage) =>
      !reusable(
        cached[stage],
        keys[stage],
        stage === "security" ? day : Infinity,
      ),
  );
  if (!needed.length) {
    console.log("Todas as verificações estão em dia.");
    return;
  }
  console.log("Verificações:", needed.join(", "));
  // Invalidate affected stages before starting, including forced reruns.
  for (const stage of needed) delete cached[stage];
  if (!env.CI) await save(cached);
  async function run(stage: Stage) {
    if (!needed.includes(stage)) return;
    const proc = Bun.spawn(commands[stage], {
      stdout: "inherit",
      stderr: "inherit",
    });
    if (await proc.exited) throw new Error(`Falha em ${stage}`);
    cached[stage] = { key: keys[stage], passedAt: Date.now() };
  }

  // Populate Cargo's cache before the offline coverage build. Its isolated
  // target directory lets it exercise default features alongside CLI-only tests.
  await run("fast");
  const results = await Promise.allSettled([
    run("coverage"),
    run("security"),
    run("data"),
    (async () => {
      await run("cli");
      await run("docs");
    })(),
  ]);
  for (const result of results)
    if (result.status === "rejected") throw result.reason;
  if (env.CI) return;
  if (!Bun.deepEquals(keys, await snapshot(await versions()))) {
    throw new Error(
      "Arquivos alterados durante a verificação. Execute novamente.",
    );
  }
  await save(cached);
}

async function save(cached: Results) {
  await mkdir(cacheDir, { recursive: true });
  const tmp = `${cacheFile}.${process.pid}`;
  await Bun.write(tmp, JSON.stringify(cached));
  await rename(tmp, cacheFile);
}

if (import.meta.main) await main();
