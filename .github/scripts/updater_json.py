import json, os, re, subprocess, sys

tag, repo = sys.argv[1], os.environ["GITHUB_REPOSITORY"]
rules = [
    (r"_amd64\.AppImage$", ["linux-x86_64", "linux-x86_64-appimage"]),
    (r"_amd64\.deb$", ["linux-x86_64-deb"]),
    (r"\.x86_64\.rpm$", ["linux-x86_64-rpm"]),
    (r"_aarch64\.AppImage$", ["linux-aarch64", "linux-aarch64-appimage"]),
    (r"_arm64\.deb$", ["linux-aarch64-deb"]),
    (r"\.aarch64\.rpm$", ["linux-aarch64-rpm"]),
    (r"_x64_en-US\.msi$", ["windows-x86_64-msi"]),
    (r"_x64-setup\.exe$", ["windows-x86_64", "windows-x86_64-nsis"]),
    (r"_arm64_en-US\.msi$", ["windows-aarch64-msi"]),
    (r"_arm64-setup\.exe$", ["windows-aarch64", "windows-aarch64-nsis"]),
    (r"_universal\.app\.tar\.gz$", ["darwin-aarch64", "darwin-x86_64", "darwin-aarch64-app", "darwin-x86_64-app"]),
]

def gh(*args):
    return subprocess.run(["gh", *args, "-R", repo], check=True, capture_output=True, text=True).stdout

os.makedirs("upd", exist_ok=True)
gh("release", "download", tag, "-p", "latest.json", "-p", "*.sig", "-D", "upd", "--clobber")
data = json.load(open("upd/latest.json"))
base = f"https://github.com/{repo}/releases/download/{tag}/"
for sig in os.listdir("upd"):
    if not sig.endswith(".sig"):
        continue
    asset = sig[:-4]
    for pattern, keys in rules:
        if re.search(pattern, asset):
            for key in keys:
                data["platforms"][key] = {"signature": open(f"upd/{sig}").read(), "url": base + asset}
json.dump(data, open("upd/latest.json", "w"), indent=2)
print(sorted(data["platforms"]))
gh("release", "upload", tag, "upd/latest.json", "--clobber")
