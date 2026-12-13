import assert from 'node:assert/strict';
import { readFile, readdir } from 'node:fs/promises';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { foregroundApp, killApp, startDaemon, stopDaemon, workDir, dataDir, root } from './fixture.mjs';

const button = (label) => $(`button=${label}`);
const sidebarSession = (name) => $(`.sidebar button[title="${name}"]`);
const dialog = () => $('dialog[open]');
const field = (label, tag) => dialog().$(`.//label[normalize-space(text()[1])="${label}"]/${tag}`);
let fixtureProfileId;
let buildHandoffId;

async function launch(name, agent = 'generic:terminal', worktreeName) {
  await $('.titlebar').$('button=New session').click();
  await dialog().waitForDisplayed();
  const picker = await field('Agent', 'select');
  await picker.$(`option[value="${agent}"]`).waitForExist();
  await picker.selectByAttribute('value', agent);
  if (agent === 'claude' || agent === 'gemini') {
    const profile = await field('Profile', 'select');
    await profile.$(`option[value="${fixtureProfileId}"]`).waitForExist();
    await profile.selectByAttribute('value', fixtureProfileId);
  }
  await dialog().$('input[required]').setValue(workDir);
  await field('Session name', 'input').setValue(name);
  if (worktreeName) {
    await field('Worktree', 'select').selectByAttribute('value', 'new');
    await field('Worktree name', 'input').setValue(worktreeName);
  }
  await button('Launch session').click();
  await dialog().waitForDisplayed({ reverse: true });
  await sidebarSession(name).waitForDisplayed();
}

async function focus(name) {
  await $('.titlebar').waitForDisplayed();
  await $('.titlebar nav').$('button=Fleet').click();
  await sidebarSession(name).waitForDisplayed();
  await sidebarSession(name).click();
  await browser.waitUntil(async () => (await sidebarSession(name).getAttribute('aria-current')) === 'true');
}

async function screenContains(text) {
  await $('.titlebar').$('button=Settings').click();
  const screenReader = await $('//label[contains(.,"Screen reader mode in terminals")]/input');
  if (!(await screenReader.isSelected())) await screenReader.click();
  await $('.titlebar nav').$('button=Fleet').click();
  const rows = await $('.xterm-accessibility-tree');
  await rows.waitForExist();
  try {
    await browser.waitUntil(async () => (await rows.getProperty('textContent')).includes(text), {
      timeoutMsg: `Terminal never rendered ${text}`,
    });
  } catch (error) {
    const state = await browser.execute(() => ({
      bufferLength: document.querySelector('.xterm-accessibility-tree')?.textContent?.trim().length,
      connectionError: Boolean(document.querySelector('.terminal-error')),
    }));
    throw new Error(`${error.message} (${JSON.stringify(state)})`, { cause: error });
  }
}

async function handoffBoard() {
  await $('.titlebar nav').$('button=Handoffs').click();
  await $('#handoff-board-heading').waitForDisplayed();
}

async function inventory() {
  await $('.titlebar nav').$('button=Inventory').click();
  await $('#inventory-heading').waitForDisplayed();
}

async function inbox() {
  await $('.titlebar nav').$('button*=Inbox').click();
  await $('#inbox-title').waitForDisplayed();
}

async function sessionInfo(name) {
  return browser.execute(async (sessionName) => {
    const { sessions } = await window.__TAURI_INTERNALS__.invoke('rpc', { method: 'session.list' });
    return sessions.find((session) => session.name === sessionName);
  }, name);
}

async function endSession(name) {
  const session = await sessionInfo(name);
  if (!session?.live) return;
  await browser.execute((id) => window.__TAURI_INTERNALS__.invoke('rpc', {
    method: 'session.kill', params: { sessionId: id },
  }), session.sessionId);
}

async function clickApproval(buttonElement) {
  await browser.execute((element) => {
    window.e2eTrustedApprovalClick = undefined;
    element.addEventListener('click', (event) => {
      window.e2eTrustedApprovalClick = event.isTrusted;
    }, { once: true });
  }, buttonElement);
  await foregroundApp();
  await browser.execute(() => window.__TAURI_INTERNALS__.invoke('e2e_focus_window'));
  await browser.waitUntil(() => browser.execute(() => window.__TAURI_INTERNALS__
    .invoke('plugin:window|is_focused', { label: 'main' })), {
    timeout: 3_000, timeoutMsg: 'Switchbay did not acquire native window focus',
  });
  await buttonElement.click();
  assert.equal(await browser.execute(() => window.e2eTrustedApprovalClick), true);
}

async function requestPermission(name) {
  await launch(name, 'claude');
  // Leaving the pane before POST avoids the documented release-to-pane path for
  // sequential Claude hooks when the terminal receives native focus.
  await inbox();
  await foregroundApp();
  await browser.waitUntil(() => browser.execute(() => document.hasFocus()));
  const session = await sessionInfo(name);
  assert.ok(session?.agentSessionId, 'The fake Claude conversation was created');
  const hook = JSON.parse(await readFile(
    join(dataDir, 'run', 'sessions', session.sessionId, 'hook.json'), 'utf8',
  ));
  const endpoint = new URL(hook.endpoint);
  assert.equal(endpoint.hostname, '127.0.0.1');
  const response = fetch(`${endpoint.href}/claude/PermissionRequest`, {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({
      session_id: session.agentSessionId,
      tool_name: 'Bash',
      tool_input: { command: 'echo fixture' },
    }),
    signal: AbortSignal.timeout(23_000),
  }).then(async (res) => ({ status: res.status, body: await res.text() }));
  // Observe rejection here, even if a UI assertion fails before awaiting the response.
  response.catch(() => {});
  const card = await $(`article[aria-label^="${name} ·"][aria-label$=" · Bash"]`);
  await card.waitForDisplayed({ timeout: 5_000 });
  const approval = await browser.execute(async (sessionId) => {
    const { approvals } = await window.__TAURI_INTERNALS__.invoke('rpc', {
      method: 'approval.list', params: { sessionId },
    });
    return approvals.map(({ approvalId, channel, status, options, expiresAt }) => ({
      approvalId, channel, status, options, remainingMs: expiresAt - Date.now(),
    }));
  }, session.sessionId);
  const pending = approval.find(({ status, channel }) => status === 'pending' && channel === 'claude_hook');
  assert.ok(pending,
    `Expected a pending Claude hook card, got ${JSON.stringify(approval)}`);
  return { card, response, approvalId: pending.approvalId };
}

describe('Switchbay desktop journeys', () => {
  before(async () => {
    await startDaemon();
    await $('.titlebar').waitForDisplayed();
    const { profile } = await browser.execute((params) => window.__TAURI_INTERNALS__.invoke('rpc', {
      method: 'profile.create', params,
    }), {
      name: 'Desktop fixtures', createDirs: false,
      claudeConfigDir: join(root, 'claude-home'), geminiCliHome: join(root, 'gemini-home'),
    });
    fixtureProfileId = profile.profileId;
  });
  after(stopDaemon);
  afterEach(async function () {
    if (this.currentTest.title.startsWith('E2E-03')) await endSession('Review shell');
    if (this.currentTest.title.startsWith('E2E-04')) {
      await endSession('Reject shell');
      await endSession('Pane question');
    }
  });

  it('E2E-01 launches a fake agent and shows Working then Done', async () => {
    await launch('Build');
    await focus('Build');
    await browser.waitUntil(async () => (await sidebarSession('Build').getAttribute('aria-label')).includes('Working'));
    await browser.waitUntil(async () => (await sidebarSession('Build').getAttribute('aria-label')).includes('Done'));
  });

  it('E2E-01 creates a real worktree for fake Gemini', async () => {
    const name = 'Worktree fixture';
    await launch(name, 'gemini', 'desktop-fixture');
    const session = await sessionInfo(name);
    const path = join(workDir, '.gemini', 'worktrees', 'desktop-fixture');
    assert.equal(session.worktree.path.toLowerCase(), path.toLowerCase());
    assert.equal(session.cwd.toLowerCase(), path.toLowerCase());
    assert.match(await readFile(join(path, '.git'), 'utf8'), /^gitdir:/);
    await endSession(name);
  });

  it('E2E-02 reattaches to the terminal after the UI restarts', async () => {
    await focus('Build');
    await screenContains('switchbay scrollback fixture');
    await browser.reloadSession();
    await focus('Build');
    await screenContains('switchbay scrollback fixture');
  });

  it('E2E-03 accepts a trusted allow click and ignores a synthetic click', async () => {
    const { card, response, approvalId } = await requestPermission('Review shell');
    const allow = await card.$('button[aria-keyshortcuts="A"]');
    await allow.waitForEnabled({ timeout: 5_000 });
    await browser.execute((element) => element.click(), allow);
    const malformed = await browser.execute(async (id) => {
      try {
        await window.__TAURI_INTERNALS__.invoke('rpc', {
          method: 'approval.respond', params: { approvalId: id, option: 'allow_once' },
        });
        return 'accepted';
      } catch {
        return 'rejected';
      }
    }, approvalId);
    assert.equal(malformed, 'rejected');
    const pending = Symbol('pending');
    assert.equal(await Promise.race([response, delay(250, pending)]), pending);
    await clickApproval(allow);
    const { status, body } = await response;
    assert.equal(status, 200);
    assert.ok(body, 'The Claude allow request returned no decision');
    assert.equal(JSON.parse(body).hookSpecificOutput.decision.behavior, 'allow');
    await card.waitForDisplayed({ reverse: true });
  });

  it('E2E-04 sends a denial message and keeps alert-only cards in the pane', async () => {
    const { card, response } = await requestPermission('Reject shell');
    const deny = await card.$('button[aria-keyshortcuts="M"]');
    await deny.waitForEnabled({ timeout: 5_000 });
    await deny.click();
    await card.$('textarea').setValue('Use the safe fixture instead');
    await clickApproval(await card.$('button=Send denial'));
    const { status, body } = await response;
    assert.equal(status, 200);
    assert.ok(body, 'The Claude deny request returned no decision');
    assert.deepEqual(JSON.parse(body).hookSpecificOutput.decision, {
      behavior: 'deny', message: 'Use the safe fixture instead',
    });

    await launch('Pane question', 'generic:waiting');
    await inbox();
    const alert = await $('article[aria-label^="Pane question ·"]');
    await alert.$('button=Answer in pane').waitForDisplayed();
    assert.equal(await alert.$('button=Allow once').isExisting(), false);
    assert.equal(await alert.$('button=Allow for session').isExisting(), false);
  });

  it('E2E-05 jumps to the oldest waiting session, then the next one', async () => {
    await launch('First question', 'generic:waiting');
    await browser.waitUntil(async () => (await sidebarSession('First question').getAttribute('aria-label')).includes('Needs'));
    await launch('Second question', 'generic:waiting');
    await browser.waitUntil(async () => (await sidebarSession('Second question').getAttribute('aria-label')).includes('Needs'));
    await focus('Second question');
    await button('Commands').click();
    await dialog().$('input').setValue('jump next waiting');
    await button('Jump to next waiting').click();
    await browser.waitUntil(async () => (await sidebarSession('First question').getAttribute('aria-current')) === 'true');
    await button('Commands').click();
    await dialog().$('input').setValue('jump next waiting');
    await button('Jump to next waiting').click();
    await browser.waitUntil(async () => (await sidebarSession('Second question').getAttribute('aria-current')) === 'true');
  });

  it('E2E-06 previews and launches a handoff package with fake agents', async () => {
    await focus('Build');
    const source = await sessionInfo('Build');
    await button('Commands').click();
    await dialog().$('input').setValue('hand off focused');
    await button('Hand off focused session').click();
    const target = await field('Target agent', 'select');
    await target.$('option[value="generic:handoff"]').waitForExist();
    await browser.waitUntil(() => target.isEnabled());
    await target.selectByAttribute('value', 'generic:handoff');
    const preview = await $('[aria-label="Handoff preview"]');
    await browser.waitUntil(async () => (await preview.getValue()).startsWith('# Handoff '));
    const dirty = await dialog().$(`.//label[contains(.,"uncommitted changes")]/input`);
    if (await dirty.isExisting()) await dirty.click();
    const launchHandoff = await button('Launch handoff');
    await browser.waitUntil(() => launchHandoff.isEnabled());
    await launchHandoff.click();
    await dialog().waitForDisplayed({ reverse: true });
    const root = join(workDir, '.switchbay', 'handoffs');
    const folders = await readdir(root);
    assert.ok(folders.length > 0);
    const handoff = await readFile(join(root, folders[0], 'HANDOFF.md'), 'utf8');
    assert.match(handoff, /^# Handoff /);
    const meta = JSON.parse(await readFile(join(root, folders[0], 'meta.json'), 'utf8'));
    assert.equal(meta.source.sessionId, source.sessionId);
    // H-01: the board lists the launched handoff and the chain links both sessions.
    await handoffBoard();
    buildHandoffId = folders[0];
    const row = await $(`tr[data-handoff-id="${folders[0]}"]`);
    await row.waitForDisplayed();
    await browser.waitUntil(async () => (await row.getText()).includes('Launched'), {
      timeoutMsg: 'handoff row never showed Launched',
    });
    assert.match(await row.getText(), /Build.*→.*Manual/s);
    await row.$('button=Chain').click();
    const chain = await $('[aria-label="Handoff chain"]');
    await browser.waitUntil(async () => (await chain.$$('li.node')).length === 2);
  });

  it('Q-02 reports a fake agent limit and waits for a handoff click', async () => {
    const name = 'Quota fixture';
    await launch(name, 'claude');
    const session = await sessionInfo(name);
    assert.ok(session?.agentSessionId);
    const hook = JSON.parse(await readFile(join(dataDir, 'run', 'sessions', session.sessionId, 'hook.json'), 'utf8'));
    const endpoint = new URL(hook.endpoint);
    assert.equal(endpoint.hostname, '127.0.0.1');
    const response = await fetch(`${endpoint.href}/claude/statusline`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        session_id: session.agentSessionId,
        rate_limits: { five_hour: { used_percentage: 100, resets_at: Math.floor(Date.now() / 1000) + 3600 } },
      }),
      signal: AbortSignal.timeout(5000),
    });
    assert.equal(response.status, 200);
    await response.text();
    const strip = $('[aria-label="Quota"]');
    await browser.waitUntil(async () => (await strip.getText()).includes('100%'));
    assert.match(await strip.getText(), /Claude statusline.*(?:just now|\d+ sec ago)/s);
    const offer = $('[aria-label="Quota handoff offer"]');
    await offer.waitForDisplayed();
    const count = () => browser.execute(async () => {
      const result = await window.__TAURI_INTERNALS__.invoke('rpc', { method: 'session.list', params: {} });
      return result.sessions.length;
    });
    const before = await count();
    assert.equal(await dialog().isExisting(), false);
    const handoff = await offer.$('button=Hand off…');
    await browser.execute((element) => element.click(), handoff);
    assert.equal(await dialog().isExisting(), false);
    assert.equal(await count(), before);
    await handoff.click();
    await dialog().waitForDisplayed();
    assert.equal(await count(), before);
    const cancel = await dialog().$('button=Cancel');
    await browser.waitUntil(() => cancel.isEnabled());
    await cancel.click();
    await dialog().waitForDisplayed({ reverse: true });
    await offer.$('button=Dismiss').click();
    await endSession(name);
  });

  it('E2E-07 keeps a session alive when the desktop process is killed', async () => {
    const recordPath = join(dataDir, 'run', 'daemon.json');
    const { pid } = JSON.parse(await readFile(recordPath, 'utf8'));
    const before = await sessionInfo('Build');
    await killApp();
    await browser.reloadSession();
    await focus('Build');
    await screenContains('switchbay scrollback fixture');
    assert.equal(JSON.parse(await readFile(recordPath, 'utf8')).pid, pid);
    assert.equal((await sessionInfo('Build')).pid, before.pid);
  });

  it('E2E-08 creates a named profile and opens the fake CLI in that account', async () => {
    await $('.titlebar nav').$('button=Profiles').click();
    const profilePanel = await $('section[aria-label="Profiles"]');
    await profilePanel.waitForDisplayed();
    await profilePanel.$('button=New profile').click();
    let form = await $('form[aria-label="New profile"]');
    await form.$('input[required]').setValue('E2E Account');
    await form.$('button=Save profile').click();
    const account = await $('article[aria-label="E2E Account"]');
    await account.waitForDisplayed();
    await account.$('button[aria-label="Edit E2E Account"]').click();
    form = await $('form[aria-label="Edit profile"]');
    await form.$('input[required]').setValue('E2E Studio');
    await form.$('button=Save profile').click();
    const studio = await $('article[aria-label="E2E Studio"]');
    await studio.waitForDisplayed();
    const workingFolder = await $('//label[contains(.,"Working folder for sign-in panes")]/input');
    await workingFolder.setValue(workDir);
    const signIn = await studio.$('button=Open Claude Code to sign in');
    const sessions = () => browser.execute(async () => (await window.__TAURI_INTERNALS__.invoke('rpc', {
      method: 'session.list', params: {},
    })).sessions.map(({ sessionId, profileId, agent }) => ({ sessionId, profileId, agent })));
    const before = await sessions();
    await browser.execute((element) => element.click(), signIn);
    assert.deepEqual(await sessions(), before);
    await signIn.click();
    const fromStudio = ({ profileId, agent }) => agent === 'claude' && profileId !== 'prf_default' && profileId !== fixtureProfileId;
    await browser.waitUntil(async () => (await sessions()).some(fromStudio));
    const launched = (await sessions()).find(fromStudio);
    const config = join(dataDir, 'profiles', 'E2E Account', 'claude');
    const profiles = await browser.execute(async () => (await window.__TAURI_INTERNALS__.invoke('rpc', {
      method: 'profile.list', params: {},
    })).profiles);
    assert.equal(profiles.find(({ profileId }) => profileId === launched.profileId)?.claudeConfigDir, config);
    await browser.execute((sessionId) => window.__TAURI_INTERNALS__.invoke('rpc', {
      method: 'session.kill', params: { sessionId },
    }), launched.sessionId);
  });

  it('E2E-09 offers native resume after a daemon crash and restart', async () => {
    await launch('Second restore fixture');
    await stopDaemon();
    await startDaemon();
    await browser.reloadSession();
    const resume = await $('button=Resume all');
    await resume.waitForDisplayed();
    assert.equal((await sessionInfo('Build')).live, false);
    assert.equal((await sessionInfo('Second restore fixture')).live, false);
    await browser.execute((element) => element.click(), resume);
    assert.equal((await sessionInfo('Build')).live, false);
    assert.equal((await sessionInfo('Second restore fixture')).live, false);
    await resume.click();
    await focus('Build');
    await screenContains('switchbay resumed fixture');
    await browser.waitUntil(async () => (await sessionInfo('Second restore fixture')).live);
    await $('[aria-label="Resume Build"]').waitForDisplayed({ reverse: true });
    await $('[aria-label="Resume Second restore fixture"]').waitForDisplayed({ reverse: true });
    await endSession('Second restore fixture');
  });

  it('J4 resumes the source with a return package from the handoff board', async () => {
    const root = join(workDir, '.switchbay', 'handoffs');
    const before = await readdir(root);
    await endSession('Build');
    await browser.waitUntil(async () => (await sessionInfo('Build')).live === false);
    await handoffBoard();
    const resume = await $(`tr[data-handoff-id="${buildHandoffId}"]`).$('button=Resume source');
    await resume.waitForDisplayed();
    await resume.click();
    const panel = await $('[aria-label="Resume source"]');
    const returnPackage = await panel.$('input[type="checkbox"]');
    assert.equal(await returnPackage.isSelected(), true);
    const go = await panel.$('button*=Resume');
    // A script click is not a user gesture and must not resume anything.
    await browser.execute((element) => element.click(), go);
    assert.equal((await sessionInfo('Build')).live, false);
    await go.click();
    const dirty = await panel.$('//label[contains(.,"uncommitted changes")]/input');
    if (await dirty.waitForExist({ timeout: 3_000 }).catch(() => false)) {
      await dirty.click();
      await go.click();
    }
    await browser.waitUntil(async () => (await sessionInfo('Build')).live, {
      timeoutMsg: 'source session was not resumed',
    });
    const after = await readdir(root);
    const created = after.filter((folder) => !before.includes(folder));
    assert.equal(created.length, 1);
    const meta = JSON.parse(await readFile(join(root, created[0], 'meta.json'), 'utf8'));
    assert.equal(meta.reason, 'resume_back');
    assert.equal(meta.target.sessionId, (await sessionInfo('Build')).sessionId);
    await screenContains('switchbay resumed fixture');
    await handoffBoard();
    const row = await $(`tr[data-handoff-id="${created[0]}"]`);
    await row.waitForDisplayed();
    assert.match(await row.getText(), /Resume back/);
    await row.$('button=Chain').click();
    const chain = await $('[aria-label="Handoff chain"]');
    await browser.waitUntil(async () => (await chain.$$('li.node')).length === 3, {
      timeoutMsg: 'chain did not show source → target → source',
    });
  });

  it('E2E-10 shows a read-only inventory with the visible-to matrix', async () => {
    await inventory();
    const screen = await $('section.inventory');
    const scanning = () => screen.$('p[role="status"]');
    await screen.$('button=Scan').click();
    const claude = await screen.$('section[data-agent="claude"]');
    await claude.waitForDisplayed({ timeout: 20_000 });
    await scanning().waitForExist({ reverse: true, timeout: 20_000 });
    const plugin = await claude.$('.//tr[th[normalize-space()="cc-plugin-agents-md@builtin"]]');
    await plugin.waitForDisplayed();
    assert.match(await plugin.getText(), /claude plugin list --json/);

    const matrix = await screen.$('table.matrix');
    assert.equal(await matrix.$('caption').getText(), 'Visible to');
    const headers = await matrix.$$('thead th').map((th) => th.getText());
    assert.deepEqual(headers.slice(1), ['Claude Code', 'Codex', 'Gemini CLI', 'Antigravity CLI']);
    const skillRow = await matrix.$('.//tbody/tr[th[contains(normalize-space(),"e2e-skill")]]');
    await skillRow.waitForDisplayed();
    assert.deepEqual(await skillRow.$$('td').map((td) => td.getText()), ['Yes', 'No', 'No', 'No']);

    assert.match(await screen.$('section[data-agent="codex"]').getText(), /not installed/);
    const gemini = await screen.$('section[data-agent="gemini"]');
    const docs = await gemini.$('.//tr[th[normalize-space()="e2e-docs"]]');
    await docs.waitForDisplayed();
    assert.match(await docs.getText(), /e2e-docs\.exe/);
    const pageText = () => browser.execute(() => document.body.innerText);
    assert.doesNotMatch(await pageText(), /E2E-SECRET/);
    for (const label of await screen.$$('button').map((b) => b.getText())) {
      assert.doesNotMatch(label, /install|enable|disable|sync|remove/i, `unexpected action ${label}`);
    }
    assert.equal(await gemini.$('.//tr[th[normalize-space()="demo"]]').isExisting(), false);

    await screen.$('button=Check MCP servers…').click();
    const confirm = await screen.$('[aria-label="Check MCP servers"]');
    await confirm.waitForDisplayed();
    const start = await confirm.$('button=Start servers and check');
    // A script click is not a user gesture and must not start any MCP server.
    await browser.execute((element) => element.click(), start);
    await delay(500);
    assert.equal(await scanning().isExisting(), false);
    assert.equal(await confirm.isDisplayed(), true);
    await start.click();
    await confirm.waitForDisplayed({ reverse: true });
    const demo = await gemini.$('.//tr[th[normalize-space()="demo"]]');
    await demo.waitForDisplayed({ timeout: 20_000 });
    const demoText = await demo.getText();
    assert.match(demoText, /not checked \(folder untrusted\)/);
    assert.match(demoText, /gemini mcp list/);
    await scanning().waitForExist({ reverse: true, timeout: 20_000 });
    assert.doesNotMatch(await pageText(), /E2E-SECRET/);
  });

  it('E2E-11 focuses the session selected by the stubbed toast transport', async () => {
    await launch('Toast question', 'generic:waiting');
    const { sessionId: target } = await sessionInfo('Toast question');
    await focus('Build');
    let toast;
    await browser.waitUntil(async () => {
      try {
        toast = JSON.parse(await readFile(join(dataDir, 'e2e-toast.json'), 'utf8'));
        return toast.sessionId === target;
      } catch (error) {
        if (error.code === 'ENOENT' || error instanceof SyntaxError) return false;
        throw error;
      }
    });
    await browser.execute((id) => window.__TAURI_INTERNALS__.invoke('e2e_click_toast', { id }), toast.id);
    await browser.waitUntil(async () => (await sidebarSession('Toast question').getAttribute('aria-current')) === 'true');
  });

  it('E2E-12 audits the desktop views with axe in light, dark and high-contrast themes', async function () {
    this.timeout(240_000);
    await launch('Accessibility restore fixture');
    await stopDaemon();
    await startDaemon();
    await browser.reloadSession();
    const axe = await readFile(new URL('../../node_modules/axe-core/axe.min.js', import.meta.url), 'utf8');
    assert.equal(await browser.execute(axe + '\nreturn window.axe.version;'), '4.14.1');

    await launch('Accessibility handoff');
    const quotaName = 'Accessibility quota';
    await launch(quotaName, 'claude');
    const quotaSession = await sessionInfo(quotaName);
    const hook = JSON.parse(await readFile(join(dataDir, 'run', 'sessions', quotaSession.sessionId, 'hook.json'), 'utf8'));
    const endpoint = new URL(hook.endpoint);
    assert.equal(endpoint.hostname, '127.0.0.1');
    const quotaResponse = await fetch(endpoint.href + '/claude/statusline', {
      method: 'POST', headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        session_id: quotaSession.agentSessionId,
        rate_limits: { five_hour: { used_percentage: 35 } },
      }),
      signal: AbortSignal.timeout(5000),
    });
    assert.equal(quotaResponse.status, 200);
    await quotaResponse.text();
    await browser.waitUntil(async () => (await $('[aria-label="Quota"]').getText()).includes('35%'));
    await launch('Accessibility alert', 'generic:waiting');
    const restore = await $('section[aria-labelledby="restore-heading"]');
    await restore.waitForDisplayed();

    const violations = [];
    const scan = async (theme, view) => {
      const result = await browser.execute(async () => {
        const { violations } = await window.axe.run(document);
        return violations.filter(({ impact }) => impact === 'serious' || impact === 'critical')
          .map(({ id, impact, nodes }) => ({ id, impact, nodes: nodes.map(({ target, failureSummary }) => ({ target, failureSummary })) }));
      });
      for (const violation of result) violations.push({ theme, view, ...violation });
    };

    for (const theme of ['light', 'dark', 'contrast']) {
      await $('.titlebar').$('button=Settings').click();
      const appearance = await $('//label[normalize-space(text()[1])="Appearance"]/select');
      await appearance.selectByAttribute('value', theme);
      await browser.waitUntil(() => browser.execute((value) => document.documentElement.dataset.theme === value, theme));
      await scan(theme, 'settings');

      await $('.titlebar').$('button=About').click();
      await $('#diagnostics-heading').waitForDisplayed();
      await scan(theme, 'about and diagnostics');

      await $('.titlebar nav').$('button=Profiles').click();
      await $('section[aria-label="Profiles"] article[aria-label="Desktop fixtures"]').waitForDisplayed();
      await scan(theme, 'profiles');

      await handoffBoard();
      const firstRow = await $('tbody tr:first-child');
      await firstRow.waitForDisplayed();
      await firstRow.$('button=Chain').click();
      await $('[aria-label="Handoff chain"] li.node:first-child').waitForDisplayed();
      await scan(theme, 'handoff board and chain');

      await inventory();
      await $('section[data-agent="claude"]').waitForDisplayed({ timeout: 20_000 });
      await scan(theme, 'inventory');

      await $('.titlebar nav').$('button=Fleet').click();
      await button('Grid').click();
      await $('.fleet-card[aria-label="Accessibility handoff"]').waitForDisplayed();
      await scan(theme, 'fleet grid');
      await restore.waitForDisplayed();
      await scan(theme, 'restore banner');
      await scan(theme, 'quota strip');

      await button('Commands').click();
      await $('dialog[aria-label="Command palette"][open]').waitForDisplayed();
      await scan(theme, 'command palette');
      await dialog().$('button=Close').click();

      await $('.titlebar').$('button=New session').click();
      await dialog().waitForDisplayed();
      await scan(theme, 'new session dialog');
      await dialog().$('button=Cancel').click();

      await focus('Accessibility handoff');
      await $('[data-terminal-pane] .xterm').waitForDisplayed();
      await scan(theme, 'focused session with terminal');
      await $('.pane-head').$('button=Hand off').click();
      await dialog().$('textarea[aria-label="Handoff preview"]').waitForDisplayed();
      await scan(theme, 'handoff dialog');
      await dialog().$('button=Cancel').click();

      const pendingName = 'Accessibility approval ' + theme;
      const { card, response } = await requestPermission(pendingName);
      try {
        await card.waitForDisplayed();
        await $('article[aria-label^="Accessibility alert ·"]').$('button=Answer in pane').waitForDisplayed();
        await scan(theme, 'inbox with pending and alert-only approvals');
      } finally {
        await endSession(pendingName);
        await response;
      }
    }
    assert.deepEqual(violations, [], JSON.stringify(violations, null, 2));
  });

  it('NFR-017 app shortcuts leave a focused terminal (no keyboard trap)', async () => {
    await launch('Keyboard escape');
    await focus('Keyboard escape');
    const textarea = await $('[data-terminal-pane] textarea.xterm-helper-textarea');
    await textarea.waitForExist();
    await browser.execute((element) => element.focus(), textarea);
    assert.equal(await browser.execute(() => Boolean(document.activeElement?.closest('[data-terminal-pane]'))), true);
    await browser.keys(['Control', 'k']);
    await $('dialog[aria-label="Command palette"][open]').waitForDisplayed();
    await browser.keys('Escape');
    await $('dialog[aria-label="Command palette"]').waitForDisplayed({ reverse: true });
    await browser.execute((element) => element.focus(), textarea);
    await browser.keys(['Control', 'Shift', 'I']);
    await browser.waitUntil(async () => (await $('.titlebar nav').$('button*=Inbox').getAttribute('aria-current')) === 'page');
  });
});
