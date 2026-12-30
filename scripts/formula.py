"""Create a tap formula alongside the four versioned release assets."""
from pathlib import Path
import hashlib, re, sys

repo, tag = sys.argv[1:]
if not re.fullmatch(r'[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+', repo) or not re.fullmatch(r'v\d+\.\d+\.\d+', tag):
    raise SystemExit("expected owner/repo and vX.Y.Z")
url = f'https://github.com/{repo}'
print(f'''class Cmdloom < Formula
  desc "Local command suggestions for Zsh"
  homepage "{url}"
  version "{tag[1:]}"
''')
for platform, suffix in [('macos', 'apple-darwin'), ('linux', 'unknown-linux-gnu')]:
    print(f'  on_{platform} do')
    for cpu, arch in [('arm', 'aarch64'), ('intel', 'x86_64')]:
        archive = f'cmdloom-{arch}-{suffix}.tar.gz'
        digest = hashlib.sha256(Path(archive).read_bytes()).hexdigest()
        print(f'''    on_{cpu} do
      url "{url}/releases/download/{tag}/{archive}"
      sha256 "{digest}"
    end''')
    print('  end\n')
print('''  def install
    bin.install "cmdloom"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/cmdloom --version")
  end
end''')
