"""The watcher of the Windows test job: which processes it reads, when, and how CI runs it."""
import datetime
import importlib.util
from pathlib import Path
import re
import unittest

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location('windows_stuck_tests', Path(__file__).with_name('windows_stuck_tests.py'))
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)

TARGET = r'D:\a\ax\ax\target-dev'
# Where cargo 1.101 puts a test program, and how nextest starts it.
TEST = TARGET + r'\debug\build\ax-orchestrator\bf6d3980b28a1744\out\schema-bf6d3980b28a1744.exe'
RUNS_A_TEST = TEST + ' --exact s11_step_thirteen_adds_node_limits_attempts_and_workflow_targets --nocapture'


class TestProcesses(unittest.TestCase):
    def test_an_executable_anywhere_under_the_build_folder_is_a_built_program(self):
        for path in [
            TEST,
            # The older place for a test program, and one built for a named target.
            TARGET + r'\debug\deps\schema-0123.exe',
            TARGET + r'\x86_64-pc-windows-msvc\release\deps\ax_cli-0123.exe',
            # cargo names the newer place with one forward slash in it.
            TARGET + r'\debug\build\ax-orchestrator/bf6d3980b28a1744\out\schema-bf6d3980b28a1744.exe',
            # Windows reports a path in the case it was opened with.
            r'd:\A\ax\ax\TARGET-DEV\debug\deps\Schema-0123.EXE',
            'D:/a/ax/ax/target-dev/debug/deps/schema-0123.exe',
        ]:
            with self.subTest(path=path):
                self.assertTrue(module.is_built_program(path, TARGET))

    def test_programs_outside_the_build_folder_are_left_alone(self):
        for path in [
            # A folder that only starts like the build folder, and ones outside it.
            r'D:\a\ax\ax\target-dev2\debug\deps\schema-0123.exe',
            r'C:\Users\runneradmin\.cargo\bin\cargo-nextest.exe',
            r'C:\Program Files\Git\usr\bin\sleep.exe',
            # Not a program.
            TARGET + r'\debug\deps\serde_derive-0123.dll',
        ]:
            with self.subTest(path=path):
                self.assertFalse(module.is_built_program(path, TARGET))

    def test_a_build_folder_given_with_a_closing_separator_is_the_same_folder(self):
        self.assertTrue(module.is_built_program(TEST, TARGET + '\\'))
        self.assertTrue(module.is_built_program(TEST, 'D:/a/ax/ax/target-dev/'))

    def test_a_test_process_is_one_started_the_way_nextest_starts_a_test(self):
        self.assertTrue(module.runs_one_test(RUNS_A_TEST))
        # Quoted as Windows reports it, and with one more word as for an ignored test.
        self.assertTrue(module.runs_one_test('"' + TEST + '" --exact tests::a_unit_test --nocapture --ignored'))
        for command_line in [
            # nextest listing the tests of a program, a build script, the shipped
            # program a test starts, and a command line that could not be read.
            TEST + ' --list --format terse',
            TARGET + r'\debug\build\openssl-sys\0123\out\build_script_main-0123.exe',
            TARGET + r'\debug\ax.exe mcp serve --exact',
            TARGET + r'\debug\ax.exe explain --exactly --nocapture-all',
            '',
        ]:
            with self.subTest(command_line=command_line):
                self.assertFalse(module.runs_one_test(command_line))

    def test_the_symbol_file_lies_beside_the_program(self):
        self.assertEqual(module.symbol_file(TEST), TEST[:-4] + '.pdb')
        self.assertEqual(module.symbol_file(TEST.upper()), TEST.upper()[:-4] + '.pdb')
        self.assertEqual(module.file_name(module.symbol_file(TEST)), 'schema-bf6d3980b28a1744.pdb')

    def test_the_build_folder_is_the_one_cargo_names(self):
        metadata = '{"packages": [], "target_directory": "D:\\\\a\\\\ax\\\\ax\\\\target-dev", "version": 1}'
        self.assertEqual(module.build_folder(metadata), TARGET)
        for broken in ('{"version": 1}', '{"target_directory": ""}', 'not json'):
            with self.subTest(broken=broken), self.assertRaises((KeyError, ValueError)):
                module.build_folder(broken)


class CaptureTimes(unittest.TestCase):
    def test_a_process_is_read_at_the_first_age_and_once_more_at_the_second(self):
        due = lambda age, taken: module.capture_due(age, taken, 300, 540)
        self.assertFalse(due(299.9, 0))
        self.assertTrue(due(300, 0))
        self.assertFalse(due(539.9, 1))
        self.assertTrue(due(540, 1))
        self.assertFalse(due(10_000, 2))

    def test_file_time_is_seconds_since_1970(self):
        self.assertEqual(module.filetime_seconds(0xD53E8000, 0x019DB1DE), 0.0)
        moment = datetime.datetime(2026, 12, 26, 11, 47, 3, tzinfo=datetime.timezone.utc)
        ticks = int((moment - datetime.datetime(1601, 1, 1, tzinfo=datetime.timezone.utc)).total_seconds()) * 10_000_000
        self.assertEqual(module.filetime_seconds(ticks & 0xFFFFFFFF, ticks >> 32), moment.timestamp())


class Watching(unittest.TestCase):
    def setUp(self):
        self.captured = []
        self.notes = []
        self.asked = []
        # pid -> command line; a pid that is not here has none that can be read.
        self.command_lines = {7: RUNS_A_TEST, 8: RUNS_A_TEST}

        def command_line(pid):
            self.asked.append(pid)
            return self.command_lines.get(pid, '')

        def capture(process, age, number):
            self.captured.append((process[0], round(age), number))
            return f'file-{number}'

        self.watch = module.Watch(TARGET, 300, 540, command_line, capture, self.notes.append)

    def test_a_test_that_ends_in_time_is_never_read(self):
        for age in (1, 59):
            self.watch.look(1000 + age, [(7, TEST, 1000.0)])
        self.assertEqual(self.captured, [])
        self.assertEqual(self.notes, [])

    def test_a_slow_test_gets_a_line_and_no_capture(self):
        self.watch.look(1192, [(7, TEST, 1000.0)])
        self.assertEqual(self.captured, [])
        self.assertEqual(self.notes, ['pid 7 age 192 s  schema-bf6d3980b28a1744.exe'])

    def test_a_process_that_stays_is_read_twice_and_no_more(self):
        for age in (290, 310, 330, 530, 550, 570, 590):
            self.watch.look(1000 + age, [(7, TEST, 1000.0)])
        self.assertEqual(self.captured, [(7, 310, 1), (7, 550, 2)])
        self.assertIn('pid 7 age 310 s: stacks written to file-1', self.notes)
        self.assertIn('pid 7 age 550 s: stacks written to file-2', self.notes)
        # What a process runs is asked once, not at every look.
        self.assertEqual(self.asked, [7])

    def test_a_process_id_used_again_is_another_process(self):
        self.watch.look(1310, [(7, TEST, 1000.0)])
        # The first one ended; much later the same id belongs to a new test.
        self.watch.look(5000, [(7, TEST, 4990.0)])
        self.watch.look(5300, [(7, TEST, 4990.0)])
        self.assertEqual(self.captured, [(7, 310, 1), (7, 310, 1)])

    def test_only_test_processes_are_read_however_old(self):
        self.command_lines[2] = TARGET + r'\debug\ax.exe mcp serve'
        self.command_lines[3] = TARGET + r'\debug\build\openssl-sys\0123\out\build_script_main-0123.exe'
        self.watch.look(9000, [
            # Not from the build folder: its command line is not even asked for.
            (1, r'C:\Users\runneradmin\.cargo\bin\cargo-nextest.exe', 1000.0),
            # From the build folder, but no test: the shipped program a test
            # started, a build script, and one whose command line cannot be read.
            (2, TARGET + r'\debug\ax.exe', 1000.0),
            (3, TARGET + r'\debug\build\openssl-sys\0123\out\build_script_main-0123.exe', 1000.0),
            (4, TEST, 1000.0),
        ])
        self.assertEqual(self.captured, [])
        self.assertEqual(self.notes, [])
        self.assertEqual(self.asked, [2, 3, 4])

    def test_the_closing_line_counts_what_was_seen(self):
        self.command_lines[2] = TARGET + r'\debug\ax.exe mcp serve'
        self.watch.look(1010, [(7, TEST, 1000.0), (8, TEST, 1005.0), (2, TARGET + r'\debug\ax.exe', 1000.0)])
        self.watch.look(1310, [(7, TEST, 1000.0)])
        self.assertEqual(
            self.watch.summary(),
            'watcher: 2 looks, 3 processes from the build folder seen in them, 2 of them a test, '
            'the oldest test 310 s, 1 captured',
        )


class InTheWorkflow(unittest.TestCase):
    CI = (ROOT / '.github' / 'workflows' / 'ci.yml').read_text(encoding='utf-8')

    def step(self, needle):
        """The text of the step that holds `needle`: from its `- ` line to the next one."""
        at = self.CI.index(needle)
        start = max(self.CI.rfind('\n      - ', 0, at), 0)
        end = self.CI.find('\n      - ', at)
        return self.CI[start:end if end != -1 else len(self.CI)]

    # The line that starts the watcher, not the comment above the step.
    STARTED = 'windows_stuck_tests.py`" --out'

    def test_the_watcher_starts_before_the_tests_and_on_windows_only(self):
        self.assertLess(self.CI.index(self.STARTED), self.CI.index('cargo nextest run'))
        self.assertIn("if: runner.os == 'Windows'", self.step(self.STARTED))
        self.assertIn('Start-Process', self.step(self.STARTED))
        # No build folder is given: the watcher asks cargo, which knows this
        # project's own (`.cargo/config.toml` sets target-dir).
        self.assertNotIn('--root', self.CI)

    def test_a_watcher_that_cannot_start_does_not_fail_the_job(self):
        step = self.step(self.STARTED)
        self.assertIn('try {', step)
        self.assertIn('} catch {', step)
        self.assertRegex(step, r'\n\s+exit 0\n')

    def test_both_captures_come_before_nextest_ends_the_process(self):
        settings = (ROOT / '.config' / 'nextest.toml').read_text(encoding='utf-8')
        found = re.search(r'slow-timeout\s*=\s*\{\s*period\s*=\s*"(\d+)s"\s*,\s*terminate-after\s*=\s*(\d+)', settings)
        self.assertIsNotNone(found, 'the ci profile no longer has a slow-timeout with terminate-after')
        ended_after = int(found[1]) * int(found[2])
        self.assertLess(module.FIRST_CAPTURE, module.SECOND_CAPTURE)
        # A look comes up to LOOK_EVERY after the age is reached, and reading takes time too.
        self.assertLessEqual(module.SECOND_CAPTURE + module.LOOK_EVERY + 20, ended_after)
        # The job uses the script's own times, the ones checked here.
        self.assertNotIn('--first', self.CI)
        self.assertNotIn('--second', self.CI)

    def test_the_stacks_are_kept_whatever_the_tests_did(self):
        upload = self.step('name: stuck-tests-windows')
        self.assertIn("if: always() && runner.os == 'Windows'", upload)
        self.assertIn('if-no-files-found: ignore', upload)
        self.assertIn("if: always() && runner.os == 'Windows'", self.step('stuck-tests.stop" | Out-Null'))


if __name__ == '__main__':
    unittest.main()
