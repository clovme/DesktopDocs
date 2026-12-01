#!/usr/bin/env node
/**
 * DesktopDocs 打包 + 提交 + GitHub Release 一体化脚本。
 *
 * 用法：
 *   pnpm tauri:build
 *   pnpm tauri:build -- --dry-run     # 只检查版本/产物/Release，不构建、不提交
 *
 * 流程：
 *   1. pnpm tauri build --features sqlcipher
 *   2. git add -A / commit / push
 *   3. 读取 src-tauri/Cargo.toml 的 package.version
 *   4. 按 v<version> 查找 GitHub Release：存在就更新，不存在就新建并上传安装包
 *
 * GitHub 认证优先读取 GH_TOKEN / GITHUB_TOKEN；没有时尝试复用 git credential helper
 * 里已经登录的令牌。手动配置示例：
 *   $env:GH_TOKEN = "github_pat_xxx"   # 需要 repo 权限
 */
import { createHash } from "node:crypto";
import { spawn, spawnSync } from "node:child_process";
import { readFile, readdir, stat, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const ARGS = process.argv.slice(2);
const DRY_RUN = ARGS.includes("--dry-run");
const GIT_ENV = {
  ...process.env,
  GIT_TERMINAL_PROMPT: "0",
  GCM_INTERACTIVE: "never",
};
const API_VERSION = "2022-11-28";
const USER_AGENT = "DesktopDocs-release-build";
const ASSET_START = "<!-- desktopdocs-release-assets:start -->";
const ASSET_END = "<!-- desktopdocs-release-assets:end -->";

function log(message) {
  console.log(`\n[release] ${message}`);
}

function warn(message) {
  console.warn(`\n[release] 注意：${message}`);
}

function fail(message) {
  throw new Error(message);
}

function runGit(args, { allowFail = false } = {}) {
  console.log(`$ git ${args.join(" ")}`);
  const result = spawnSync("git", args, {
    cwd: ROOT,
    stdio: "inherit",
    env: GIT_ENV,
  });
  if (result.error) fail(result.error.message);
  if (result.status !== 0 && !allowFail) {
    fail(`git ${args[0]} 退出码 ${result.status}`);
  }
  return result.status;
}

function captureGit(args, { allowFail = false } = {}) {
  const result = spawnSync("git", args, {
    cwd: ROOT,
    encoding: "utf8",
    env: GIT_ENV,
  });
  if (result.error) fail(result.error.message);
  if (result.status !== 0 && !allowFail) {
    fail(`git ${args[0]} 失败：${(result.stderr || "").trim()}`);
  }
  return (result.stdout || "").trim();
}

function runCommand(command, args) {
  console.log(`\n$ ${command} ${args.join(" ")}`);
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, {
      cwd: ROOT,
      stdio: "inherit",
      shell: process.platform === "win32",
      env: process.env,
    });
    child.on("error", reject);
    child.on("close", (code) => {
      if (code === 0) resolve();
      else reject(new Error(`${command} 退出码 ${code}`));
    });
  });
}

async function readVersion() {
  const cargoPath = path.join(ROOT, "src-tauri", "Cargo.toml");
  const lines = (await readFile(cargoPath, "utf8")).split(/\r?\n/);
  let inPackage = false;
  for (const raw of lines) {
    const line = raw.trim();
    if (line.startsWith("[") && line.endsWith("]")) {
      inPackage = line === "[package]";
      continue;
    }
    if (!inPackage) continue;
    const match = line.match(/^version\s*=\s*"([^"]+)"/);
    if (match) return match[1];
  }
  fail("src-tauri/Cargo.toml 里没有找到 [package].version");
}

/**
 * Tauri 安装包文件名/版本元数据读取的是 tauri.conf.json 的 version。
 * 以 Cargo.toml 的 package.version 为准，构建前自动对齐，避免出现
 * release 是 v0.2.0、安装包却还叫 0.1.0 的情况。
 */
async function syncTauriConfigVersion(version) {
  const configPath = path.join(ROOT, "src-tauri", "tauri.conf.json");
  const config = JSON.parse(await readFile(configPath, "utf8"));
  if (config.version === version) return;

  log(`同步 tauri.conf.json 版本：${config.version || "(空)"} -> ${version}`);
  if (DRY_RUN) return;
  config.version = version;
  await writeFile(configPath, `${JSON.stringify(config, null, 2)}\n`, "utf8");
}

function parseGitHubRemote(url) {
  const clean = url.replace(/\.git$/, "").replace(/\/$/, "");
  const match = clean.match(/github\.com[:/]([^/]+)\/([^/]+)$/i);
  if (!match) fail(`origin 不是 GitHub 仓库：${url}`);
  return { owner: match[1], repo: match[2] };
}

function splitRepo() {
  const remote = captureGit(["remote", "get-url", "origin"]);
  return parseGitHubRemote(remote);
}

function tokenFromEnv() {
  return process.env.GH_TOKEN || process.env.GITHUB_TOKEN || process.env.DD_GITHUB_TOKEN || "";
}

/** 复用 Git 已保存的 GitHub 凭据；不要把密码打印到日志里。 */
function tokenFromGitCredential() {
  const result = spawnSync("git", ["credential", "fill"], {
    cwd: ROOT,
    input: "protocol=https\nhost=github.com\n\n",
    encoding: "utf8",
    env: GIT_ENV,
    timeout: 10000,
  });
  if (result.error || result.status !== 0) return "";
  for (const line of (result.stdout || "").split(/\r?\n/)) {
    if (line.startsWith("password=")) return line.slice("password=".length).trim();
  }
  return "";
}

function resolveToken() {
  return tokenFromEnv() || tokenFromGitCredential();
}

async function githubApi(route, { token, method = "GET", body, allow404 = false } = {}) {
  const headers = {
    Accept: "application/vnd.github+json",
    "User-Agent": USER_AGENT,
    "X-GitHub-Api-Version": API_VERSION,
  };
  if (token) headers.Authorization = `Bearer ${token}`;
  if (body !== undefined) headers["Content-Type"] = "application/json";

  const response = await fetch(`https://api.github.com${route}`, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await response.text();

  if (allow404 && response.status === 404) return null;
  if (!response.ok) {
    fail(`GitHub API ${response.status}：${text.slice(0, 300) || response.statusText}`);
  }
  return text ? JSON.parse(text) : null;
}

function repoRoute(repo) {
  return `/repos/${encodeURIComponent(repo.owner)}/${encodeURIComponent(repo.repo)}`;
}

async function getRelease(repo, token, tag) {
  return githubApi(`${repoRoute(repo)}/releases/tags/${encodeURIComponent(tag)}`, {
    token,
    allow404: true,
  });
}

async function collectAssets() {
  const bundleDir = path.join(ROOT, "src-tauri", "target", "release", "bundle");
  const bundleDirs = ["nsis", "msi"];
  const assets = [];

  for (const name of bundleDirs) {
    const dir = path.join(bundleDir, name);
    let entries;
    try {
      entries = await readdir(dir, { withFileTypes: true });
    } catch (error) {
      if (error.code === "ENOENT") continue;
      throw error;
    }
    for (const entry of entries) {
      if (!entry.isFile()) continue;
      if (!/\.(exe|msi|sig)$/i.test(entry.name)) continue;
      const file = path.join(dir, entry.name);
      const info = await stat(file);
      const data = await readFile(file);
      assets.push({
        name: entry.name,
        path: file,
        size: info.size,
        sha256: createHash("sha256").update(data).digest("hex").toUpperCase(),
      });
    }
  }

  assets.sort((a, b) => a.name.localeCompare(b.name));
  if (assets.length === 0) {
    fail("没有在 src-tauri/target/release/bundle 下找到安装包，请先完成 tauri build");
  }
  return assets;
}

function formatSize(bytes) {
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

function assetsBlock(assets, commit) {
  const lines = [
    ASSET_START,
    "## 安装包",
    "",
  ];
  for (const asset of assets) {
    lines.push(
      `- \`${asset.name}\`（${formatSize(asset.size)}）`,
      `  - SHA-256：\`${asset.sha256}\``,
    );
  }
  lines.push(
    "",
    `- 构建提交：\`${commit.slice(0, 7)}\``,
    ASSET_END,
  );
  return lines.join("\n");
}

function mergeBody(existing, block) {
  if (!existing) return block;
  if (existing.includes(ASSET_START) && existing.includes(ASSET_END)) {
    const start = existing.indexOf(ASSET_START);
    const end = existing.indexOf(ASSET_END) + ASSET_END.length;
    return `${existing.slice(0, start)}${block}${existing.slice(end)}`.trim();
  }
  // 兼容旧 Release 里没有标记的“## 安装包”段落，避免重复追加。
  const section = existing.indexOf("\n## 安装包");
  if (section !== -1) {
    return `${existing.slice(0, section).trimEnd()}\n\n${block}`.trim();
  }
  return `${existing.trimEnd()}\n\n${block}`.trim();
}

async function ensureTag(repo, tag, commit) {
  const remoteTag = captureGit(["ls-remote", "--tags", "origin", `refs/tags/${tag}`], {
    allowFail: true,
  });
  let remoteCommit = "";
  for (const line of remoteTag.split(/\r?\n/)) {
    if (!line) continue;
    const [hash, ref] = line.split(/\s+/);
    if (ref.endsWith("^{}")) remoteCommit = hash;
    else if (!remoteCommit) remoteCommit = hash;
  }

  if (remoteCommit && remoteCommit !== commit) {
    fail(`标签 ${tag} 已存在，但指向 ${remoteCommit.slice(0, 7)}，不是当前提交 ${commit.slice(0, 7)}；请先提高 Cargo.toml 版本号`);
  }

  const localTag = spawnSync("git", ["rev-parse", "-q", "--verify", `refs/tags/${tag}^{}`], {
    cwd: ROOT,
    encoding: "utf8",
    env: GIT_ENV,
  });
  const localCommit = localTag.status === 0 ? (localTag.stdout || "").trim() : "";
  if (localCommit && localCommit !== commit) {
    fail(`本地标签 ${tag} 指向 ${localCommit.slice(0, 7)}，不是当前提交 ${commit.slice(0, 7)}；请先提高 Cargo.toml 版本号`);
  }

  if (!localCommit) {
    runGit(["tag", "-a", tag, "-m", `文档笔记 ${tag}`]);
  }
  if (!remoteCommit) {
    runGit(["push", "origin", tag]);
  }
  log(`标签 ${tag} 已指向当前提交`);
}

async function uploadAsset(repo, token, releaseId, asset) {
  const url =
    `https://uploads.github.com${repoRoute(repo)}/releases/${releaseId}/assets` +
    `?name=${encodeURIComponent(asset.name)}`;
  const data = await readFile(asset.path);
  const response = await fetch(url, {
    method: "POST",
    headers: {
      Authorization: `Bearer ${token}`,
      Accept: "application/vnd.github+json",
      "User-Agent": USER_AGENT,
      "X-GitHub-Api-Version": API_VERSION,
      "Content-Type": "application/octet-stream",
      "Content-Length": String(data.length),
    },
    body: data,
  });
  const text = await response.text();
  if (!response.ok) {
    fail(`上传 ${asset.name} 失败（${response.status}）：${text.slice(0, 300)}`);
  }
}

async function createOrUpdateRelease(repo, token, tag, commit, assets) {
  let release = await getRelease(repo, token, tag);
  const block = assetsBlock(assets, commit);
  const name = `文档笔记 DesktopDocs ${tag}`;
  const body = release
    ? mergeBody(release.body || "", block)
    : `文档笔记 DesktopDocs ${tag}\n\n自动构建的 Windows x64 安装包。\n\n${block}`;

  if (release) {
    log(`已有 Release ${tag}（${release.html_url}），更新说明和安装包`);
    release = await githubApi(`${repoRoute(repo)}/releases/${release.id}`, {
      token,
      method: "PATCH",
      body: { name, body },
    });
  } else {
    log(`没有 Release ${tag}，创建新的 Release`);
    release = await githubApi(`${repoRoute(repo)}/releases`, {
      token,
      method: "POST",
      body: {
        tag_name: tag,
        target_commitish: commit,
        name,
        body,
        draft: false,
        prerelease: false,
      },
    });
  }

  const existingAssets = new Map((release.assets || []).map((asset) => [asset.name, asset]));
  for (const asset of assets) {
    const old = existingAssets.get(asset.name);
    if (old) {
      log(`删除旧资产 ${asset.name}`);
      await githubApi(`${repoRoute(repo)}/releases/assets/${old.id}`, {
        token,
        method: "DELETE",
      });
    }
    log(`上传 ${asset.name}（${formatSize(asset.size)}）`);
    await uploadAsset(repo, token, release.id, asset);
  }

  log(`Release 完成：${release.html_url}`);
}

async function main() {
  if (ARGS.includes("--help") || ARGS.includes("-h")) {
    console.log("用法：pnpm tauri:build [-- --dry-run]");
    return;
  }

  const repo = splitRepo();
  const branch = captureGit(["rev-parse", "--abbrev-ref", "HEAD"]);
  if (branch === "HEAD") fail("当前处于 detached HEAD，无法自动提交到分支");

  const version = await readVersion();
  const tag = `v${version}`;
  const token = resolveToken();

  log(`仓库：${repo.owner}/${repo.repo}`);
  log(`分支：${branch}，版本：${version}，标签：${tag}`);

  if (!DRY_RUN && !token) {
    fail("找不到 GitHub 令牌。请设置 GH_TOKEN（需要 repo 权限），或先用 git 登录一次 GitHub");
  }

  let existingRelease = null;
  try {
    existingRelease = await getRelease(repo, token, tag);
  } catch (error) {
    if (!DRY_RUN) throw error;
    warn(`读取 Release 失败：${error.message}`);
  }

  if (DRY_RUN) {
    const assets = await collectAssets().catch(() => []);
    log(`Release 状态：${existingRelease ? `已存在，将更新 ${existingRelease.html_url}` : "不存在，将新建"}`);
    log(`找到 ${assets.length} 个安装包：`);
    for (const asset of assets) console.log(`  - ${asset.name}（${formatSize(asset.size)}）`);
    log("dry-run 结束：没有构建、提交或调用发布接口");
    return;
  }

  log("开始 tauri build（sqlcipher）");
  await syncTauriConfigVersion(version);
  await runCommand("pnpm", ["tauri", "build", "--features", "sqlcipher"]);
  log("打包完成");

  const assets = await collectAssets();
  log(`准备上传 ${assets.length} 个安装包`);

  log("提交工作区改动");
  runGit(["add", "-A"]);
  const staged = spawnSync("git", ["diff", "--cached", "--quiet"], {
    cwd: ROOT,
    env: GIT_ENV,
  });
  if (staged.status === 1) {
    runGit(["commit", "-m", `chore(release): ${tag}`]);
  } else if (staged.status === 0) {
    log("没有需要提交的改动");
  } else {
    fail("检查暂存区失败");
  }

  const commit = captureGit(["rev-parse", "HEAD"]);
  log(`推送 ${branch} 到 origin`);
  runGit(["push", "origin", `HEAD:${branch}`]);

  if (!existingRelease) {
    await ensureTag(repo, tag, commit);
  } else {
    log(`Release ${tag} 已存在，保留原标签不移动`);
  }

  await createOrUpdateRelease(repo, token, tag, commit, assets);
  log("全部完成");
}

main().catch((error) => {
  console.error(`\n[release] 失败：${error.message}`);
  process.exitCode = 1;
});
