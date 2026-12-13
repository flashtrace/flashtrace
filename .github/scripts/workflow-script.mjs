// Shared harness for the workflow test suites: they exercise a workflow's
// actual inline script under bash, with GitHub replaced by a strict mock.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import { join } from 'node:path';

const bash = process.platform === 'win32'
  ? join(process.env.ProgramFiles ?? String.raw`C:\Program Files`, 'Git', 'bin', 'bash.exe')
  : 'bash';

// Returns the workflow's text and its single inline `run: |` script,
// unindented, so a suite can both inspect the file and execute the script.
export function loadWorkflow(fileName) {
  const workflow = readFileSync(new URL(`../workflows/${fileName}`, import.meta.url), 'utf8')
    .replaceAll('\r\n', '\n');
  const runBlocks = workflow.split('        run: |\n');
  if (runBlocks.length !== 2) {
    throw new Error(`${fileName}: expected one inline workflow script, found ${runBlocks.length - 1}`);
  }
  return { workflow, script: runBlocks[1].replace(/^ {10}/gm, '') };
}

// Runs the script after `prelude` (typically a mocked gh) with `environment`
// on top of the current one.
export function runScript(script, environment, prelude = '') {
  const result = spawnSync(bash, ['--noprofile', '--norc', '-s'], {
    input: prelude + script,
    encoding: 'utf8',
    timeout: 20_000,
    env: { ...process.env, ...environment },
  });
  assert.ifError(result.error);
  assert.equal(result.signal, null);
  return result;
}

// workflow_run hands secrets and a write token to the run, so such a workflow
// must never fetch or execute the PR's code, and PR-controlled values reach
// its script only through env, never interpolated into it.
export function assertMetadataOnlyWorkflowRun({ workflow, script }) {
  assert.match(workflow, /^ {2}workflow_run:$/m);
  assert.doesNotMatch(workflow, /^ {2}pull_request(_target)?:$/m);
  assert.doesNotMatch(workflow, /actions\/(checkout|download-artifact)/);
  assert.doesNotMatch(script, /\$\{\{/);
}
