"""Ouvre le programme avec un petit jeu libre fabriqué ici, le ferme, et vérifie ce qu'il laisse.

    python tests/essai.py target/release/snes-recomp.exe
    python tests/essai.py jeu essai.sfc
"""
import os, struct, subprocess, sys, tempfile, time
from pathlib import Path


def game():
    """32 Ko : la couleur du fond suit un compteur, gardé aussi dans la mémoire à pile."""
    code = bytes.fromhex(
        "78 18 FB E2 30"  # processeur en mode natif, registres de 8 bits
        "A9 8F 8D 00 21  A9 00 8D 21 21  A9 1F 8D 22 21  A9 00 8D 22 21  A9 0F 8D 00 21  A9 81 8D 00 42"
    )
    loop = len(code)
    code += bytes.fromhex("CB  E6 00  A9 00 8D 21 21  A5 00 8D 22 21  A5 00 4A 4A 8D 22 21  A5 00 8F 00 00 70  80")
    code += struct.pack("b", loop - len(code) - 1)
    rom = bytearray(32768)
    rom[: len(code)] = code
    rom[0x100] = 0x40  # interruptions : RTI
    rom[0x7FC0:0x7FDC] = b"ESSAI LIBRE".ljust(21) + bytes([0x20, 2, 5, 3, 1, 0, 0])
    for at in (0x7FE4, 0x7FE6, 0x7FE8, 0x7FEA, 0x7FEE, 0x7FF4, 0x7FF8, 0x7FFA, 0x7FFE):
        rom[at : at + 2] = struct.pack("<H", 0x8100)
    rom[0x7FFC:0x7FFE] = struct.pack("<H", 0x8000)
    total = (sum(rom) + 0x1FE) & 0xFFFF
    rom[0x7FDC:0x7FE0] = struct.pack("<HH", total ^ 0xFFFF, total)
    return bytes(rom)


def main():
    exe = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory() as d:
        d = Path(d)
        (d / "Essai libre.sfc").write_bytes(game())
        env = {**os.environ, "APPDATA": str(d), "XDG_DATA_HOME": str(d)}
        kept = d / "snes-recomp"
        states = []
        # La seconde fois reprend la partie de la première.
        for _ in range(2):
            run = subprocess.Popen([str(exe), str(d / "Essai libre.sfc")], env=env)
            time.sleep(15)
            if run.poll() is not None:
                sys.exit(f"le programme s'est arrêté seul (code {run.returncode})\n" + told(kept))
            if os.name == "nt":
                subprocess.run(["taskkill", "/PID", str(run.pid)], check=True)
            else:
                run.terminate()
            run.wait(20)
            state = kept / "sauvegardes" / "Essai libre.reprise.etat"
            if not state.exists():
                sys.exit("la partie n'a pas été gardée\n" + told(kept))
            states.append(state.read_bytes())
        if (kept / "plantage.txt").exists():
            sys.exit(told(kept))
        if states[0] == states[1]:
            sys.exit("la partie n'avance pas")
        print("ouverture, fermeture et reprise : bien")


def told(kept):
    p = kept / "plantage.txt"
    return p.read_text("utf-8", "replace") if p.exists() else ""


if __name__ == "__main__":
    if sys.argv[1] == "jeu":
        Path(sys.argv[2]).write_bytes(game())  # le jeu seul
    else:
        main()
