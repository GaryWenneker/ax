"""Regression coverage for the CI boundaries: never skip backend source changes."""
import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location('ci_changes', Path(__file__).with_name('ci-changes.py'))
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)


class ChangeClassification(unittest.TestCase):
    def test_frontend_source_and_embedded_assets_only(self):
        self.assertEqual(module.classify(['crates/ax-web/web-ui/src/App.tsx', 'crates/ax-web/web-ui/dist/assets/index.js']), {'backend': False, 'frontend': True, 'installers': False})

    def test_backend_web_routes_are_backend(self):
        self.assertEqual(module.classify(['crates/ax-web/src/api.rs']), {'backend': True, 'frontend': True, 'installers': False})

    def test_rust_and_dependency_inputs(self):
        for path in ['database/schema/global.db.schema.sql', 'Cargo.lock', 'crates/ax-core/Cargo.toml', '.cargo/config.toml', 'tests/integration.rs', 'rust-toolchain.toml']:
            with self.subTest(path=path):
                self.assertTrue(module.classify([path])['backend'])

    def test_mixed_change_keeps_backend_checks(self):
        self.assertTrue(module.classify(['crates/ax-web/web-ui/src/App.tsx', 'crates/ax-server/src/lib.rs'])['backend'])

    def test_docs_and_screenshots_do_not_build_runtime(self):
        self.assertEqual(module.classify(['site/public/screenshots/cc-settings.png', 'site/src/content/docs/guides/command-center.md']), {'backend': False, 'frontend': False, 'installers': False})

    def test_ci_configuration_validates_frontend(self):
        self.assertEqual(module.classify(['scripts/ci-changes.py']), {'backend': False, 'frontend': True, 'installers': True})

    def test_ci_workflow_and_nextest_config_run_rust_tests(self):
        self.assertEqual(module.classify(['.github/workflows/ci.yml']), {'backend': True, 'frontend': True, 'installers': True})
        self.assertEqual(module.classify(['.config/nextest.toml']), {'backend': True, 'frontend': True, 'installers': False})

    def test_website_change_runs_nothing(self):
        paths = ['site/src/components/MinimalDownload.astro', 'site/src/styles/minimal-home.css',
                 'site/tests/home-minimal.test.ts', 'site/package-lock.json', 'scripts/deploy-netlify.ps1']
        self.assertEqual(module.classify(paths), {'backend': False, 'frontend': False, 'installers': False})

    def test_installers_and_their_site_copies_run_installer_tests(self):
        for path in ['install-slim.sh', 'install-admin.ps1', 'site/public/install-slim.sh',
                     'scripts/test-install-signature.sh', 'scripts/package-slim-release.sh',
                     'scripts/zip_folder.py']:
            with self.subTest(path=path):
                self.assertEqual(module.classify([path]), {'backend': False, 'frontend': False, 'installers': True})

    def test_installer_names_elsewhere_are_not_installers(self):
        self.assertFalse(module.classify(['docs/install-notes.sh'])['installers'])


class BaseChoice(unittest.TestCase):
    def test_newest_verified_ancestor_wins(self):
        ancestors = {'b', 'c'}
        self.assertEqual(module.choose_base('h', ['x', 'b', 'c'], lambda sha, head: sha in ancestors), 'b')

    def test_head_itself_is_not_its_own_base(self):
        self.assertEqual(module.choose_base('h', ['h', 'c'], lambda sha, head: True), 'c')

    def test_nothing_verified_means_everything_runs(self):
        self.assertIsNone(module.choose_base('h', [], lambda sha, head: True))
        self.assertIsNone(module.choose_base('h', ['x'], lambda sha, head: False))


if __name__ == '__main__':
    unittest.main()
