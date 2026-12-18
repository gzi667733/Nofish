"""从 GeoNames 的 cities15000.zip 和 CN.zip 生成离线城市表，数据来源见 docs/third-party/weather.txt。"""
import re
import sys
from pathlib import Path
from zipfile import ZipFile

def places(path, name, china):
    with ZipFile(path) as archive, archive.open(name + ".txt") as rows:
        for raw in rows:
            row = raw.decode("utf-8").split("\t")
            kind = row[7]
            if china and kind not in ("PPLC", "PPLA", "PPLA2", "PPLA3", "ADM2", "ADM3"):
                continue
            if not row[17] or not row[2]:
                continue
            aliases = [s for s in row[3].split(",") if re.fullmatch("[一-龥]{2,24}", s)]
            if kind.startswith("ADM"):
                aliases = [s for s in aliases if s.endswith(("市","区","县","州","旗","盟","地区"))]
            names = list(dict.fromkeys([row[2], *aliases]))
            priority = (row[8] in ("CN","HK","MO","TW"), kind in ("PPLC","PPLA","PPLA2"),
                        not kind.startswith("ADM"), int(row[14] or 0))
            yield priority, row[0], "\t".join([f"{float(row[4]):.2f}", f"{float(row[5]):.2f}",row[17],"|".join(names)])

def main():
    rows = list(places(sys.argv[1], "cities15000", False))
    rows.extend(places(sys.argv[2], "CN", True))
    seen = set()
    asset = Path(__file__).resolve().parents[1] / "native/nofish-desktop/assets/cities.tsv"
    with asset.open("w", encoding="utf-8", newline="\n") as out:
        for _, key, line in sorted(rows, reverse=True):
            if key not in seen:
                out.write(line + "\n")
                seen.add(key)
    print(len(seen), "cities")

if __name__ == "__main__":
    main()
