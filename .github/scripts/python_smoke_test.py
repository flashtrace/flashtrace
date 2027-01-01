"""Installs the Python wheel the way a user gets it and runs the installed CLI.

The wheel of the given target is built around the given binary, installed
offline into a fresh virtual environment - which also proves that pip accepts
its platform tags on this machine. The installed command must be the binary
itself and print its version; `python -m flashtrace_cli` also runs examples
whose output is compared against the e2e snapshots. Nothing touches a registry and nothing in the
checkout changes; the work happens in a temp directory, and the wheel lands
in the given wheel directory, so the release publishes the very wheel tested.

The version comes from Cargo.toml, as the wheel's version comes from the
release version, so the binary's own version must match the wheel it ships in.

Usage: python .github/scripts/python_smoke_test.py <target> <binary> [<wheel-directory>]
"""

import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

import python_wheel

REPOSITORY_ROOT = Path(__file__).resolve().parents[2]
IS_WINDOWS = os.name == "nt"
SCRIPTS_DIRECTORY = "Scripts" if IS_WINDOWS else "bin"

# a value carrying quotes, a space, a non-ASCII character and a trailing
# backslash: the spellings argument passing on Windows gets wrong first
UNUSUAL_ARGUMENT = 'a "b" ü\\'

failures = []


def check(name, passed, detail=""):
    print(f"{'ok  ' if passed else 'FAIL'} {name}")
    if not passed:
        failures.append(f"{name}\n{detail}" if detail else name)


def describe(result):
    return f"exit {result.returncode}\n--- stdout\n{result.stdout}\n--- stderr\n{result.stderr}"


def run(command, cwd, environment=None):
    """Runs a command and returns its result with stdout and stderr decoded exactly."""
    result = subprocess.run(command, cwd=cwd, env=environment, capture_output=True)
    result.stdout = result.stdout.decode("utf-8", errors="replace")
    result.stderr = result.stderr.decode("utf-8", errors="replace")
    return result


# The lines "[package]", 'name = "flashtrace"', 'version = "..."', in that
# order and adjacent, as the release workflow reads and bumps them - never
# just the first version line, which may be a dependency's. Windows runners
# check the file out with CRLF line endings.
def read_cargo_version():
    manifest = (REPOSITORY_ROOT / "Cargo.toml").read_text(encoding="utf-8")
    blocks = re.findall(r'^\[package\]\r?\nname = "flashtrace"\r?\nversion = "([^"]*)"\r?$', manifest, re.MULTILINE)
    if len(blocks) != 1:
        raise SystemExit('Cargo.toml carries no single [package] / name = "flashtrace" / version block')
    return blocks[0]


# The binary is a build output inside this checkout - target/ in CI, the
# extracted archive in the release build - and the wheel directory is the
# one the release uploads from, so a path leading elsewhere is refused
# rather than read or written.
def read_arguments():
    if len(sys.argv) not in (3, 4):
        raise SystemExit("usage: python .github/scripts/python_smoke_test.py <target> <binary> [<wheel-directory>]")
    target = sys.argv[1]
    binary = (REPOSITORY_ROOT / sys.argv[2]).resolve()
    if REPOSITORY_ROOT not in binary.parents:
        raise SystemExit(f"the binary must lie inside the checkout {REPOSITORY_ROOT}: {binary}")
    wheel_directory = None
    if len(sys.argv) == 4:
        wheel_directory = (REPOSITORY_ROOT / sys.argv[3]).resolve()
        if REPOSITORY_ROOT not in wheel_directory.parents:
            raise SystemExit(f"the wheel directory must lie inside the checkout {REPOSITORY_ROOT}: {wheel_directory}")
    return target, binary, wheel_directory


# The macOS tag promises the oldest macOS the binary starts on; rustc decides
# what that is, so the tag follows the toolchain that built the binary.
def check_macos_deployment_target(target, wheel):
    if "apple-darwin" not in target:
        return
    toolchain = run(["rustc", "--print", "deployment-target", "--target", target], REPOSITORY_ROOT)
    deployment_target = toolchain.stdout.strip().removeprefix("MACOSX_DEPLOYMENT_TARGET=").replace(".", "_")
    check(
        f"the wheel's macOS tag names rustc's deployment target {deployment_target}",
        toolchain.returncode == 0 and f"-macosx_{deployment_target}_" in wheel.name,
        f"wheel {wheel.name}\n{describe(toolchain)}",
    )


def pip_install(python, wheel, work_directory, *options):
    return run(
        [str(python), "-m", "pip", "install", "--no-index", "--no-deps", "--disable-pip-version-check", "--no-cache-dir", *options, str(wheel)],
        work_directory,
    )


def install(work_directory, wheel):
    environment = work_directory / "environment"
    subprocess.run([sys.executable, "-m", "venv", str(environment)], check=True)
    python = environment / SCRIPTS_DIRECTORY / ("python.exe" if IS_WINDOWS else "python")
    installation = pip_install(python, wheel, work_directory)
    check("pip installs the wheel offline on this machine", installation.returncode == 0, describe(installation))
    if installation.returncode != 0:
        raise SystemExit(report(work_directory))
    return environment, python


def read_snapshot(name):
    return (REPOSITORY_ROOT / "tests" / "e2e-expect" / f"{name}.txt").read_bytes().decode("utf-8")


def check_version(label, command, work_directory, version):
    version_run = run([*command, "--version"], work_directory)
    check(
        f"{label} --version prints {version}",
        version_run.returncode == 0 and version_run.stdout == f"{version}\n" and version_run.stderr == "",
        describe(version_run),
    )


def check_installed_command(target, environment, binary, work_directory, version):
    command = environment / SCRIPTS_DIRECTORY / python_wheel.binary_name_of(target)
    check(
        f"the installed command {SCRIPTS_DIRECTORY}/{command.name} is the binary itself",
        command.is_file() and command.read_bytes() == binary.read_bytes(),
    )
    if not IS_WINDOWS:
        check("the installed command is executable", command.is_file() and os.stat(command).st_mode & 0o111 == 0o111)
    check_version("flashtrace", [str(command)], work_directory, version)
    return command


def check_find_binary(name, python, command, work_directory, environment=None):
    located = run([str(python), "-c", "import flashtrace_cli; print(flashtrace_cli.find_binary())"], work_directory, environment)
    check(
        name,
        # the same file, not the same spelling: temp paths may run through a symlink
        located.returncode == 0 and os.path.isfile(located.stdout.strip()) and os.path.samefile(located.stdout.strip(), command),
        describe(located),
    )


# pip install --target moves the files after recording them: read from this
# directory, the record's ../../bin leads to the virtual environment's own
# command on macOS and Linux, and nowhere on Windows.
def check_target_install(target, environment, python, wheel, work_directory):
    target_directory = environment / "lib" / "target"
    installation = pip_install(python, wheel, work_directory, "--target", str(target_directory))
    check("pip installs the wheel with --target", installation.returncode == 0, describe(installation))
    check_find_binary(
        "find_binary locates the binary of a --target install",
        python,
        target_directory / "bin" / python_wheel.binary_name_of(target),
        work_directory,
        {**os.environ, "PYTHONPATH": str(target_directory)},
    )


# Two snapshots suffice: the e2e suite pins the output, these runs prove that
# the module reaches the binary and passes arguments, output and exit code
# through. Each runs in a fresh copy of its example.
def check_module(python, work_directory, version):
    label = "python -m flashtrace_cli"
    command = [str(python), "-m", "flashtrace_cli"]
    check_version(label, command, work_directory, version)

    snapshot_runs = [
        ("a clean project", "basic", 0),
        ("a project with defects", "diagnostics", 1),
    ]
    for name, example, status in snapshot_runs:
        project = work_directory / "examples" / example
        shutil.copytree(REPOSITORY_ROOT / "examples" / example, project)
        result = run(command, project)
        check(
            f"{label}: {name} exits {status} and matches {example}.default",
            # Windows prints backslash paths, which tests/e2e.rs normalizes too
            result.returncode == status and result.stderr == "" and result.stdout.replace("\\", "/") == read_snapshot(f"{example}.default"),
            describe(result),
        )

    argument_run = run([*command, "--format", UNUSUAL_ARGUMENT], work_directory)
    check(
        f"{label} passes arguments through unchanged",
        argument_run.returncode == 2 and f'"{UNUSUAL_ARGUMENT}"' in argument_run.stderr,
        describe(argument_run),
    )


# Without its binary the module explains instead of crashing
def check_missing_binary(python, command, work_directory):
    command.unlink()
    missing_run = run([str(python), "-m", "flashtrace_cli", "--version"], work_directory)
    check(
        "a missing binary exits 2 with an explanation",
        missing_run.returncode == 2 and "is missing; reinstall it with: pip install --force-reinstall flashtrace-cli" in missing_run.stderr,
        describe(missing_run),
    )


def report(work_directory):
    if failures:
        print(f"\n{len(failures)} check(s) failed; the environment remains in {work_directory}\n", file=sys.stderr)
        for failure in failures:
            print(f"{failure}\n", file=sys.stderr)
        return 1
    shutil.rmtree(work_directory, ignore_errors=True)
    print("\nAll checks passed.")
    return 0


def main():
    target, binary, wheel_directory = read_arguments()
    version = read_cargo_version()
    work_directory = Path(tempfile.mkdtemp(prefix="flashtrace-python-smoke-"))
    wheel = python_wheel.build_wheel(REPOSITORY_ROOT, target, version, binary, wheel_directory or work_directory / "wheels")
    print(f"Smoke-testing {wheel.name} with {binary}")

    check_macos_deployment_target(target, wheel)
    environment, python = install(work_directory, wheel)
    command = check_installed_command(target, environment, binary, work_directory, version)
    check_find_binary("find_binary locates the installed command", python, command, work_directory)
    check_target_install(target, environment, python, wheel, work_directory)
    check_module(python, work_directory, version)
    check_missing_binary(python, command, work_directory)
    return report(work_directory)


if __name__ == "__main__":
    sys.exit(main())
