"""Check the declarations reachable from the Rust facade's Error variants."""

import difflib
import html
import re
import sys
from pathlib import Path


def declaration(path):
    # Stable rustdoc inlines the facade's reexports. Include the link titles
    # to distinguish types with the same name in different crates.
    match = re.search(
        r'<pre class="rust item-decl"><code>(.*?)</code></pre>',
        path.read_text(encoding="utf-8"),
        re.DOTALL,
    )
    if match is None:
        raise ValueError(f"{path} has no rustdoc item declaration")
    text = re.sub(r'<a [^>]*title="\w+ ([^"]+)"[^>]*>[^<]+</a>', r"\1", match[1])
    text = text.replace("</div>", "</div>\n")
    return html.unescape(re.sub(r"<[^>]*>", "", text)).strip()


def main():
    directory = Path(sys.argv[1]) / "ferrigura"
    names = ("enum.Error", "struct.ParseError", "enum.TextError")
    actual = "\n\n".join(declaration(directory / f"{name}.html") for name in names) + "\n"
    expected_path = Path(__file__).with_name("rust-errors.txt")
    expected = expected_path.read_text(encoding="utf-8")
    if actual != expected:
        difference = difflib.unified_diff(
            expected.splitlines(keepends=True),
            actual.splitlines(keepends=True),
            fromfile=str(expected_path),
            tofile="facade rustdoc",
        )
        sys.stderr.writelines(difference)
        sys.exit("Public Rust error types changed. Review decision 0022 before changing the contract.")


if __name__ == "__main__":
    main()
