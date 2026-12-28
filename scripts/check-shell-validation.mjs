/* global window, document */
// The part of `check-shell-ui.mjs` about "Validar" (Construir) and the notice of interrupted operations. The mock is
// installed in every scenario, since Construir reads the checks and the window reads the notice; its calls are kept apart
// in `window.__lumeValidationCalls`. Only the validation scenario starts a check.

const ALPHA = '/work/alpha'
const RUN_WORDS = ['com as suas permissões', 'O Lume não isola o comando']

/** What the mocked shell holds when the page opens. */
export const VALIDATION_STORE = {
  overview: {
    supported: true,
    timeLimitMinutes: 15,
    checks: [
      { id: 'cargo-test', command: 'cargo test', kind: 'test', script: null, programFound: true },
      { id: 'npm-lint', command: 'npm run lint', kind: 'lint', script: '<b>eslint</b> .', programFound: false },
    ],
    running: null,
    runs: [],
  },
  report: { operations: [], pendingDecisions: 0 },
}

/** The same, after a start that found a check interrupted. */
export const INTERRUPTED_STORE = {
  ...VALIDATION_STORE,
  report: { operations: [{ workspace: ALPHA, kind: 'validation', detectedAt: '2026-12-20T12:00:00.000Z' }], pendingDecisions: 0 },
}

/** Runs in the page after the other mocks: it answers the commands of the area and leaves the others to them. */
export function installValidationMock(store) {
  if (!window.__TAURI_INTERNALS__) return
  const general = window.__TAURI_INTERNALS__.invoke
  const calls = (window.__lumeValidationCalls = [])
  let channel = null
  const end = (status, exitCode, output) => {
    store.overview.runs.unshift({
      id: `run-${store.overview.runs.length + 1}`, workspace: '/work/alpha', executionId: 'e1', kind: 'test', command: 'cargo', args: ['test'],
      status, exitCode, durationMs: 61500, outputSummary: output, artifacts: [], startedAt: '2026-12-20T12:00:00.000Z',
      completedAt: '2026-12-20T12:01:01.500Z', error: status === 'failed' ? 'O comando terminou com falha.' : null,
    })
    window.__TAURI_INTERNALS__.runCallback(channel, { message: { kind: 'finished', status }, index: 0 })
  }
  window.__lumeValidationEnd = end
  const replies = {
    validation_overview: () => store.overview,
    operations_interrupted: () => store.report,
    validation_start(payload) {
      channel = Number(payload.onEvent.slice('__CHANNEL__:'.length))
      return null
    },
    validation_cancel() {
      setTimeout(() => end('cancelled', null, ''), 0)
      return null
    },
  }
  window.__TAURI_INTERNALS__.invoke = async (command, payload) => {
    if (!replies[command]) return general(command, payload)
    calls.push({ command, payload })
    return JSON.parse(JSON.stringify(replies[command](payload)))
  }
}

export async function validationFlow(page, check) {
  const inputs = (command) =>
    page.evaluate((name) => window.__lumeValidationCalls.filter((call) => call.command === name).map((call) => call.payload.input), command)
  const notice = page.getByTestId('interrupted-notice')
  await notice.waitFor({ timeout: 8000 })
  check((await notice.locator('details').getAttribute('open')) === null, 'the notice of interrupted operations starts closed')
  await notice.locator('summary').click()
  check((await notice.textContent()).includes('Nada foi repetido nem desfeito'), 'the notice says that nothing was repeated or undone')
  check((await notice.locator('li').textContent()) === 'Verificação do projeto · alpha', 'the notice names the operation and its project')
  await notice.getByRole('button', { name: 'Fechar', exact: true }).click()
  await notice.waitFor({ state: 'detached', timeout: 8000 })

  await page.getByRole('button', { name: 'Construir', exact: true }).click()
  const area = page.getByTestId('validation')
  const button = (name) => area.getByRole('button', { name, exact: true })
  await area.getByTestId('validation-check').first().waitFor({ timeout: 8000 })
  check(await button('Executar npm run lint').isDisabled(), 'a check without its program cannot start')
  check((await area.locator('b').count()) === 0, 'the script of the project is drawn as text')
  check((await inputs('validation_start')).length === 0, 'opening Construir runs nothing')

  await start(page, area, button, check)
  await page.keyboard.press('Escape')
  await area.getByTestId('validation-confirm').waitFor({ state: 'detached', timeout: 8000 })
  check((await inputs('validation_start')).length === 0, 'the first press and Esc run nothing')

  await start(page, area, button, check)
  await area.getByTestId('confirm-yes').click()
  await area.getByText('Executando cargo test…', { exact: true }).waitFor({ timeout: 8000 })
  check(await button('Executar cargo test').isDisabled(), 'one check runs at a time')
  const sent = JSON.stringify(await inputs('validation_start'))
  check(sent === JSON.stringify([{ workspace: ALPHA, check: 'cargo-test' }]), `a start names its project and its check, and nothing else (${sent})`)
  await page.evaluate(() => window.__lumeValidationEnd('failed', 101, `<img src=x onerror="window.__lumeInjected = true">\n${'longa '.repeat(200)}`))
  const run = area.getByTestId('validation-run')
  await run.waitFor({ timeout: 8000 })
  const words = await run.textContent()
  check(['cargo test', '1 min 1 s', 'código de saída 101', 'Falhou'].every((part) => words.includes(part)), `a run shows its command, duration, exit code and status (${words})`)
  await run.getByRole('button', { name: 'Ver a saída de cargo test', exact: true }).click()
  const output = run.getByTestId('validation-output')
  check((await output.textContent()).startsWith('<img'), 'the output is drawn as text')
  check((await output.locator('img').count()) === 0 && (await page.evaluate(() => window.__lumeInjected)) === undefined, 'nothing in the output runs')
  check(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth), 'a long line scrolls inside the output')

  await start(page, area, button, check)
  await area.getByTestId('confirm-yes').click()
  await area.getByTestId('validation-running').getByRole('button', { name: 'Cancelar', exact: true }).click()
  await area.getByText('Verificação cancelada. Os processos foram encerrados.', { exact: true }).waitFor({ timeout: 8000 })
  check((await run.count()) === 2, 'a cancelled run is listed')
  await page.getByRole('button', { name: 'Ajustes', exact: true }).click()
}

/** Opens the confirmation and checks what it says; the caller confirms or leaves it. */
async function start(page, area, button, check) {
  await button('Executar cargo test').click()
  const confirm = area.getByTestId('validation-confirm')
  await confirm.waitFor({ timeout: 8000 })
  const words = await confirm.textContent()
  check(words.includes('cargo test') && words.includes(ALPHA), 'the confirmation shows the exact command and the folder')
  check(RUN_WORDS.every((part) => words.includes(part)), 'the confirmation says what the command may do')
  await page.waitForFunction(() => document.activeElement?.textContent === 'Cancelar')
}
