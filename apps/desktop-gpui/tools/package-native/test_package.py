"""Portable packager tests; the fake compiler inspects NSIS source, not a Windows install."""
import argparse
import importlib.util
from pathlib import Path
import os
import plistlib
import struct
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location("native_package", Path(__file__).with_name("package.py"))
pkg = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pkg)


def pe(path, machine=0x8664, dll=False, normal=(), delay=()):
    # Synthetic PE metadata only. It has no executable instructions.
    data = bytearray(0x1200)
    data[:2] = b"MZ"
    struct.pack_into("<I", data, 60, 64)
    struct.pack_into("<4sHHIIIHH", data, 64, b"PE\0\0", machine, 1, 0, 0, 0, 240,
                     0x2002 if dll else 2)
    optional, raw, section_rva = 88, 0x200, 0x1000
    struct.pack_into("<H", data, optional, 0x20b)
    struct.pack_into("<I", data, optional + 60, raw)
    struct.pack_into("<I", data, optional + 108, 16)
    struct.pack_into("<8sIIII", data, optional + 240, b".idata", 0x1000, section_rva, 0x1000, raw)
    next_name = 0x400
    for names, index, stride, name_offset, begin in ((normal, 1, 20, 12, 0),
                                                   (delay, 13, 32, 4, 0x200)):
        if not names:
            continue
        struct.pack_into("<II", data, optional + 112 + index * 8, section_rva + begin,
                         (len(names) + 1) * stride)
        for i, name in enumerate(names):
            name_bytes = name.encode("ascii") + b"\0"
            descriptor = raw + begin + i * stride
            if index == 13:
                struct.pack_into("<I", data, descriptor, 1)
            struct.pack_into("<I", data, descriptor + name_offset, section_rva + next_name)
            data[raw + next_name:raw + next_name + len(name_bytes)] = name_bytes
            next_name += len(name_bytes)
    path.write_bytes(data)
    return path


class PackagingMetadata(unittest.TestCase):
    def setUp(self):
        self.temp = self.enterContext(tempfile.TemporaryDirectory())
        self.base = Path(self.temp)
        self.stage, self.target = self.base / "stage", self.base / "target"
        self.stage.mkdir()
        self.target.mkdir()
        (self.base / "unrelated-private-data.txt").write_text("never include this")
        self.args = argparse.Namespace(
            binary=pe(self.base / "nuvio.exe"),
            runtime=[pe(self.base / "libmpv-2.dll", dll=True)],
            runtime_license=self.base / "runtime.txt",
            engine=[], speech_runtime=[], licenses=None,
            enable_protocol=False, makensis="mock",
        )
        self.args.runtime_license.write_text("test runtime notices")
        self.more = set()

    def compiler(self, *args, cwd):
        self.assertEqual(args, ("mock", "installer.nsi"))
        self.script = (cwd / "installer.nsi").read_text()
        staged = {p.relative_to(cwd).as_posix() for p in cwd.rglob("*") if p.is_file()}
        self.assertEqual(staged, {
            "installer.nsi", "side.bmp", "Nuvio RD.exe", "icon.ico", "LICENSE.txt", "RuntimeNotices.txt",
        } | {dll.name.lower() for dll in self.args.runtime} | self.more)
        (cwd / "Nuvio RD-Setup.exe").write_bytes(b"synthetic test stand-in")

    def test_debian_glib_dependencies_and_directory_modes(self):
        self.args.maintainer = "Test <test@example.org>"
        self.stage.chmod(0o700)
        libraries = ["libgio-2.0.so.0", "libgobject-2.0.so.0", "libglib-2.0.so.0"]
        readelf = ["interpreter:", "Name: GLIBC_2.39",
                   " ".join(f"Shared library: [{lib}]" for lib in libraries)]
        with patch.object(pkg, "elf_arch", return_value="amd64"), patch.object(
            pkg, "output", side_effect=readelf
        ), patch.object(pkg, "run"):
            pkg.linux(self.args, self.stage, self.target)
        control = (self.stage / "DEBIAN/control").read_text()
        self.assertIn("Package: nuvio-rd\n", control)
        entry = (self.stage / "usr/share/applications/io.github.haaihond.NuvioRs.desktop").read_text()
        self.assertIn("Name=Nuvio RD\n", entry)
        self.assertIn("Exec=nuvio-rd %f\n", entry)
        self.assertTrue((self.stage / "usr/bin/nuvio-rd").is_file())
        self.assertEqual(control.count("libglib2.0-0t64 | libglib2.0-0"), 1)
        if os.name == "posix":
            for folder in (self.stage, self.stage / "DEBIAN", self.stage / "usr/bin"):
                self.assertEqual(folder.stat().st_mode & 0o777, 0o755)

    def test_windows_uses_only_explicit_payload_and_no_protocol_by_default(self):
        with patch.object(pkg, "run", self.compiler):
            out = pkg.windows(self.args, self.stage, self.target)
        self.assertTrue(out.is_file())
        self.assertIn('File "libmpv-2.dll"', self.script)
        self.assertNotIn("Software\\Classes", self.script)
        self.assertNotIn("MUI_PAGE_COMPONENTS", self.script)
        self.assertNotIn("RMDir /r", self.script)
        self.assertIn("UninstallString", self.script)
        self.assertIn('"DisplayName" "Nuvio RD"', self.script)
        self.assertIn(r'CreateShortcut "$SMPROGRAMS\Nuvio RD.lnk"', self.script)
        self.assertEqual(out.name, f"Nuvio RD-{pkg.VERSION}-x64-Setup.exe")
        self.assertEqual((self.stage / "icon.ico").read_bytes(), (pkg.ICONS / "icon.ico").read_bytes())
        self.assertIn('!define MUI_ICON "icon.ico"', self.script)
        self.assertIn('!define MUI_UNICON "icon.ico"', self.script)
        self.assertIn(r'"DisplayIcon" "$INSTDIR\icon.ico"', self.script)
        self.assertIn(r'"$INSTDIR\Nuvio RD.exe" "" "$INSTDIR\icon.ico"', self.script)
        self.assertIn("io.github.haaihond.NuvioRs", self.script)

    def test_windows_opt_in_scheme_and_quoted_executable(self):
        self.args.enable_protocol = True
        with patch.object(pkg, "run", self.compiler):
            pkg.windows(self.args, self.stage, self.target)
        self.assertIn('Section /o "Handle nuvio-gpui links"', self.script)
        self.assertIn(r'\DefaultIcon" "" "$INSTDIR\icon.ico"', self.script)
        self.assertIn("MUI_PAGE_COMPONENTS", self.script)
        self.assertIn(' --open-uri $\\"%1$\\"', self.script)
        self.assertIn("ReadRegStr $0", self.script)
        self.assertNotIn("x-scheme-handler/nuvio;", self.script)

    def test_mingw_cxx_runtime_basename_and_direct_import(self):
        cpp = pe(self.base / "libstdc++-6.dll", dll=True, normal=("kernel32.dll", "uxtheme.dll"))
        self.args.runtime = [
            pe(self.base / "libmpv-2.dll", dll=True, normal=(cpp.name,)), cpp,
        ]
        with patch.object(pkg, "run", self.compiler):
            self.assertTrue(pkg.windows(self.args, self.stage, self.target).is_file())
        self.assertIn('File "libstdc++-6.dll"', self.script)
        for name in ("../libstdc++-6.dll", "bin/libstdc++-6.dll", "c:libstdc++-6.dll"):
            self.assertIsNone(pkg.DLL_NAME.fullmatch(name))

    def test_first_party_media_os_imports_and_duplicate_descriptors(self):
        names = ("avicap32.dll", "usp10.dll", "wsock32.dll", "KERNEL32.dll", "kernel32.dll")
        runtime = pe(self.base / "libmpv-2.dll", dll=True, normal=names)
        self.assertEqual(set(pkg.pe_imports(runtime)), {n.lower() for n in names})
        self.assertTrue(all(pkg.windows_inbox_import(n.lower()) for n in names))
        self.args.runtime = [runtime]
        with patch.object(pkg, "run", self.compiler):
            self.assertTrue(pkg.windows(self.args, self.stage, self.target).is_file())
        for name in names:
            self.assertNotIn(f'File "{name.lower()}"', self.script)
        self.args.runtime.append(pe(self.base / "usp10.dll", dll=True))
        with self.assertRaisesRegex(ValueError, "Do not bundle Windows inbox"):
            pkg.windows(self.args, self.stage, self.target)

    def test_engines_speech_and_licenses_have_their_folders(self):
        licenses = self.base / "licenses"
        (licenses / "engine").mkdir(parents=True)
        (licenses / "engine" / "MIT.txt").write_text("terms")
        (licenses / "NOTICE.md").write_text("notice")
        self.args.engine = [pe(self.base / "nuvio_engine.dll", dll=True), pe(self.base / "nuvio-usenet.exe")]
        self.args.speech_runtime = [
            pe(self.base / "sherpa-onnx-c-api.dll", dll=True, normal=("onnxruntime.dll",)),
            pe(self.base / "onnxruntime.dll", dll=True),
        ]
        self.args.licenses = licenses
        self.more = {
            "binaries/nuvio_engine.dll", "binaries/nuvio-usenet.exe", "audiosync-runtime/onnxruntime.dll",
            "audiosync-runtime/sherpa-onnx-c-api.dll", "licenses/NOTICE.md", "licenses/engine/MIT.txt",
        }
        with patch.object(pkg, "run", self.compiler):
            pkg.windows(self.args, self.stage, self.target)
        self.assertIn('SetOutPath "$INSTDIR\\licenses\\engine"\n  File "licenses\\engine\\MIT.txt"', self.script)
        # Every file is removed by its name, and then each folder, the inner ones first.
        for name in self.more:
            self.assertIn(f'Delete "$INSTDIR\\{name.replace("/", chr(92))}"', self.script)
        removed = [line.strip() for line in self.script.splitlines() if line.strip().startswith("RMDir")]
        self.assertEqual(removed, [
            'RMDir "$INSTDIR\\licenses\\engine"', 'RMDir "$INSTDIR\\audiosync-runtime"',
            'RMDir "$INSTDIR\\binaries"', 'RMDir "$INSTDIR\\licenses"', 'RMDir "$INSTDIR"',
        ])
        # What a folder needs has to be in it: the program's own DLLs are not found from there.
        self.args.speech_runtime.pop()
        with self.assertRaisesRegex(ValueError, "sherpa-onnx-c-api.dll requires unstaged"):
            pkg.windows(self.args, self.stage, self.target)
        self.args.engine = [pe(self.base / "other.exe")]
        with self.assertRaisesRegex(ValueError, "Not one of the app's engines"):
            pkg.windows(self.args, self.stage, self.target)

    def test_a_version_installed_before_is_replaced_and_nothing_else(self):
        with patch.object(pkg, "run", self.compiler):
            pkg.windows(self.args, self.stage, self.target)
        core = self.script.split('Section "Uninstall"')[0]
        self.assertLess(core.index('StrCmp $0 "$INSTDIR" 0 foreign'), core.index("ExecWait"))
        self.assertLess(core.index("is running. Quit it first"), core.index("ExecWait"))
        self.assertLess(core.index("ExecWait"), core.index("fresh:"))
        self.assertIn("InstallDirRegKey HKCU", core)

    def test_the_side_of_the_last_page_is_a_whole_bitmap(self):
        data = pkg.plain_bitmap(3, 2, 0x112233)
        # Rows of 9 bytes fill up to 12.
        self.assertEqual(len(data), 54 + 24)
        self.assertEqual(struct.unpack_from("<2sI", data), (b"BM", len(data)))
        self.assertEqual(data[54:57], b"\x33\x22\x11")

    def test_an_optional_delayed_library_may_be_missing(self):
        mpv = pe(self.base / "libmpv-2.dll", dll=True, normal=("kernel32.dll",), delay=("VSScript.dll",))
        self.assertEqual(pkg.pe_imports(mpv), {"kernel32.dll"})
        at_once = pe(self.base / "libmpv-2.dll", dll=True, normal=("VSScript.dll",))
        self.assertEqual(pkg.pe_imports(at_once), {"vsscript.dll"})

    def test_mismatched_runtime_machine_is_rejected(self):
        self.args.runtime = [pe(self.base / "libmpv-2.dll", machine=0xaa64, dll=True)]
        with self.assertRaisesRegex(ValueError, "Wrong-architecture"):
            pkg.windows(self.args, self.stage, self.target)

    def test_requires_transitive_and_delay_loaded_dependencies(self):
        self.args.binary = pe(self.base / "nuvio.exe", normal=("KERNEL32.dll",),
                              delay=("libmpv-2.dll", "WINspool.drv"))
        mpv = pe(self.base / "libmpv-2.dll", dll=True, normal=("AVCodec.dll",),
                 delay=("VCRUNTIME140.dll", "api-ms-win-crt-runtime-l1-1-0.dll"))
        codec = pe(self.base / "AvCodec.dll", dll=True, normal=("bcrypt.dll", "DecoderSupport.dll"))
        self.args.runtime = [mpv, codec]
        with patch.object(pkg, "run") as compiler:
            with self.assertRaisesRegex(ValueError, "libmpv-2.dll requires unstaged Windows DLL.*vcruntime140.dll"):
                pkg.windows(self.args, self.stage, self.target)
            compiler.assert_not_called()
        self.assertEqual(list(self.stage.iterdir()), [])
        redist = pe(self.base / "vcruntime140.dll", dll=True, normal=("ucrtbase.dll",))
        self.args.runtime.append(redist)
        with patch.object(pkg, "run") as compiler:
            with self.assertRaisesRegex(ValueError, "AvCodec.dll requires unstaged Windows DLL.*decodersupport.dll"):
                pkg.windows(self.args, self.stage, self.target)
            compiler.assert_not_called()
        support = pe(self.base / "decodersupport.dll", dll=True)
        self.args.runtime.append(support)
        with patch.object(pkg, "run", self.compiler):
            out = pkg.windows(self.args, self.stage, self.target)
        self.assertTrue(out.is_file())
        self.assertIn('File "vcruntime140.dll"', self.script)
        self.assertIn('File "decodersupport.dll"', self.script)
        self.assertNotIn('File "kernel32.dll"', self.script)

    def test_rejects_inbox_and_two_mpv_aliases(self):
        self.args.runtime.append(pe(self.base / "kernel32.dll", dll=True))
        with self.assertRaisesRegex(ValueError, "Do not bundle Windows inbox"):
            pkg.windows(self.args, self.stage, self.target)
        self.args.runtime[-1] = pe(self.base / "mpv-2.dll", dll=True)
        with self.assertRaisesRegex(ValueError, "Select exactly one"):
            pkg.windows(self.args, self.stage, self.target)

    def test_rejects_malformed_normal_and_delay_metadata(self):
        exe = pe(self.base / "synthetic.exe", normal=("good.dll",), delay=("later.dll",))
        original = exe.read_bytes()
        self.assertEqual(pkg.pe_imports(exe), {"good.dll", "later.dll"})
        for offset, value, message in [
            (0x200 + 12, 0x900000, "RVA"),
            (0x400, 0x00, "delay import attributes"),
            (88 + 112 + 8 + 4, 20, "terminator"),
        ]:
            with self.subTest(offset=offset):
                mutable = bytearray(original)
                struct.pack_into("<I", mutable, offset, value)
                exe.write_bytes(mutable)
                with self.assertRaisesRegex(ValueError, message):
                    pkg.pe_imports(exe)
        bad = pe(self.base / "unsafe-basename.exe", normal=("child/library.dll",))
        with self.assertRaisesRegex(ValueError, "plain DLL basename"):
            pkg.pe_imports(bad)

    def test_macos_bundle_identifies_the_installed_app_and_executable(self):
        self.args.bundle_only = True
        self.args.runtime = []
        self.args.runtime_license = None
        engine = self.base / "nuvio-usenet"
        engine.write_bytes(b"macOS Usenet engine")
        self.args.engine = [engine]
        with patch.object(pkg, "VERSION", "0.1.0-beta.1"), patch.object(pkg.sys, "platform", "darwin"), patch.object(
            pkg, "output", side_effect=lambda tool, *args: "arm64" if tool == "lipo" else ""
        ):
            bundle = pkg.mac(self.args, self.stage, self.target)
        self.assertEqual(bundle.name, "Nuvio RD.app")
        contents = bundle / "Contents"
        info = plistlib.loads((contents / "Info.plist").read_bytes())
        self.assertEqual(info["CFBundleIdentifier"], "io.github.haaihond.NuvioRs")
        self.assertEqual(info["CFBundleShortVersionString"], "0.1.0")
        self.assertEqual(info["CFBundleVersion"], "0.1.0b1")
        for key in ("CFBundleName", "CFBundleDisplayName", "CFBundleExecutable"):
            self.assertEqual(info[key], "Nuvio RD")
        self.assertEqual((contents / "MacOS" / info["CFBundleExecutable"]).read_bytes(),
                         self.args.binary.read_bytes())
        self.assertEqual((contents / "MacOS" / "nuvio-usenet").read_bytes(), engine.read_bytes())
        self.assertTrue((contents / "Resources" / (info["CFBundleIconFile"] + ".icns")).is_file())

    def test_macho_linkage_rejects_an_unresolved_bundle_dependency(self):
        def otool(_, flag, path):
            if flag == "-l":
                return "cmd LC_RPATH\n cmdsize 40\n path @loader_path (offset 12)\n"
            return "app:\n\t@rpath/libmpv.2.dylib (compatibility version 2.0.0, current version 2.0.0)\n"
        with patch.object(pkg, "output", otool):
            with self.assertRaisesRegex(ValueError, "unstaged"):
                pkg.validate_macho_links(self.args.binary, set())
            pkg.validate_macho_links(self.args.binary, {"libmpv.2.dylib"})

    def test_sym_link_cannot_select_an_unintended_file(self):
        link = self.base / "linked.exe"
        link.symlink_to(self.args.binary)
        with self.assertRaisesRegex(ValueError, "explicit regular artifact"):
            pkg.artifact(link)


if __name__ == "__main__":
    unittest.main()
