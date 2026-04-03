function detectOS() {
  const ua = navigator.userAgent.toLowerCase();
  const platform = (navigator.userAgentData?.platform || navigator.platform || "").toLowerCase();
  if (platform.includes("win") || ua.includes("windows")) return "windows";
  if (platform.includes("mac") || ua.includes("mac os")) return "macos";
  if (platform.includes("linux") || ua.includes("linux")) return "linux";
  return "unknown";
}

function pickRecommended(packages, os) {
  if (os === "windows") return packages.find((p) => p.target.includes("windows"));
  if (os === "macos") return packages.find((p) => p.target.includes("apple-darwin"));
  if (os === "linux") return packages.find((p) => p.target.includes("linux"));
  return undefined;
}

function formatSize(bytes) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(1)} GB`;
}

async function applySiteConfig() {
  try {
    const cfg = await (await fetch("./site.config.json")).json();
    document.getElementById("site-kicker").textContent = cfg.kicker || "OpenClaw Offline";
    document.getElementById("site-title").textContent = cfg.title || "OpenClaw 下载中心";
    document.getElementById("site-subtitle").textContent = cfg.subtitle || "根据你的系统自动推荐离线安装包。";
    document.documentElement.style.setProperty("--accent", cfg.accent || "#2b7a57");
    document.documentElement.style.setProperty("--bg-a", cfg.backgroundA || "#f7f5ea");
    document.documentElement.style.setProperty("--bg-b", cfg.backgroundB || "#d7efe0");
  } catch {
    // Keep defaults when config file is missing.
  }
}

async function render() {
  await applySiteConfig();

  const detectedOS = detectOS();
  const detectedLabel = {
    windows: "Windows",
    macos: "macOS",
    linux: "Linux",
    unknown: "未知系统",
  }[detectedOS];
  document.getElementById("detected-os").textContent = `识别到系统：${detectedLabel}`;

  const manifest = await (await fetch("./downloads/manifest.json")).json();
  const packages = Array.isArray(manifest.packages) ? manifest.packages : [];

  const recommended = pickRecommended(packages, detectedOS);
  const recommendedLink = document.getElementById("recommended-link");
  if (recommended) {
    recommendedLink.classList.remove("disabled");
    recommendedLink.removeAttribute("aria-disabled");
    recommendedLink.href = `./downloads/${recommended.file}`;
    recommendedLink.textContent = `下载 ${recommended.file}`;
  } else {
    recommendedLink.classList.add("disabled");
    recommendedLink.setAttribute("aria-disabled", "true");
    recommendedLink.textContent = "当前无推荐包";
  }

  const list = document.getElementById("package-list");
  list.innerHTML = "";
  if (packages.length === 0) {
    const li = document.createElement("li");
    li.textContent = "暂无安装包，请先运行 packaging/package.ps1 生成。";
    list.appendChild(li);
    return;
  }

  for (const pkg of packages) {
    const li = document.createElement("li");
    const a = document.createElement("a");
    a.href = `./downloads/${pkg.file}`;
    a.textContent = pkg.file;
    li.appendChild(a);

    const meta = document.createElement("span");
    meta.textContent = `  (${pkg.target}, ${formatSize(pkg.size)}, sha256: ${pkg.sha256.slice(0, 12)}...)`;
    li.appendChild(meta);
    list.appendChild(li);
  }
}

render().catch((err) => {
  document.getElementById("detected-os").textContent = `加载失败: ${err.message}`;
});
