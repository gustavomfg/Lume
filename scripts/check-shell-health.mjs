/* global window, document */
// The "Saúde do projeto" part of `check-shell-ui.mjs`: the mocked replies of its commands, and the flow over the project with
// no index, the evaluation, its report, a refused evaluation, an insight marked as resolved and an evaluation with no change.
// The calls are kept in `window.__lumeHealthCalls`.

const INPUT = '{"workspace":"/work/alpha"}'

/** Runs in the page after the general mock: it answers the health commands and leaves the others to that mock. */
export function installHealthMock() {
  const general = window.__TAURI_INTERNALS__.invoke
  const calls = (window.__lumeHealthCalls = [])
  const at = '2026-12-28T12:30:00.000Z'
  const none = ['Sem dados: nenhuma sugestão de segurança foi registrada. Isso não mostra que não há problemas.']
  const category = (name, status, available, signals, checks) => ({ category: name, status, available, expected: 3, signals, checks })
  const full = {
    indexed: true,
    evaluation: {
      evaluatedAt: at,
      categories: [
        category('testing', 'partial', 2, 1, ['Sinal: Nenhum arquivo de teste encontrado']),
        category('security', 'not-assessed', 0, 0, none),
        category('release', 'assessed', 3, 0, ['A última execução de build passou.']),
      ],
    },
    signals: [
      {
        // A title may come from a model: its markup must stay text.
        title: '<img src=x onerror="window.__lumeInjected = true"> sinal', description: 'Uma explicação.', category: 'testing', severity: 'high',
        confidence: 60, confirmed: true, firstSeenAt: at, hidden: 2,
        evidence: [{ path: `src/${'pasta-longa/'.repeat(12)}a.rs`, detail: '120 KiB.', validity: 'stale' }],
      },
      { title: 'Um sinal antigo', description: 'Outra explicação.', category: 'release', severity: 'low', confidence: 50, confirmed: false, firstSeenAt: at, hidden: 0, evidence: [] },
    ],
    insights: [{ id: 'insight-1', title: 'Mudanças sem verificação', explanation: 'Por quê.', action: 'O que fazer.' }],
    changes: { comparable: true, appeared: ['Sinal novo'], resolved: [], severityChanged: [], categories: [{ category: 'testing', from: 'not-assessed', to: 'partial' }] },
    outdated: ['index'],
    history: [{ evaluatedAt: at, signals: 2, severe: 1, notAssessed: 1 }],
  }
  let report = { indexed: false, evaluation: null, signals: [], insights: [], changes: null, outdated: [], history: [] }
  let evaluations = 0
  window.__TAURI_INTERNALS__.invoke = async (command, payload) => {
    if (!command.startsWith('project_health_')) return general(command, payload)
    calls.push({ command, input: JSON.stringify(payload.input) })
    if (command === 'project_health_evaluate') {
      evaluations += 1
      if (evaluations === 2) throw { code: 'index-busy', message: 'Já existe uma indexação em andamento.' }
      if (evaluations === 1) report = full
    }
    if (command === 'project_health_resolve_insight') report = { ...report, insights: [] }
    return JSON.parse(JSON.stringify(report))
  }
}

export async function healthFlow(page, check, sizes) {
  const button = (scope, name) => scope.getByRole('button', { name, exact: true })
  await button(page, 'Revisar').click()
  await page.getByTestId('open-health').click()
  const panel = page.getByTestId('project-health')
  await panel.getByTestId('health-empty').waitFor({ timeout: 8000 })
  check((await page.getByTestId('open-health').getAttribute('aria-pressed')) === 'true', 'the pulse is pressed while the health is open')
  check((await panel.textContent()).includes('Nada é enviado'), 'the health says that nothing is sent')
  await panel.getByTestId('health-open-index').click()
  await page.getByTestId('project-index').waitFor({ timeout: 8000 })
  await page.getByTestId('open-health').click()

  await button(panel, 'Avaliar mesmo assim').click()
  const categories = panel.getByTestId('health-category')
  await categories.first().waitFor({ timeout: 8000 })
  const security = categories.filter({ hasText: 'Segurança' })
  const words = await security.textContent()
  check(words.includes('Sem dados') && words.includes('não tem dados para avaliar'), 'a category without data says so')
  check(!/Verificada|nenhum sinal|saudável/i.test(words), 'a category without data does not read as a good result')
  await security.getByText('Como foi decidido', { exact: true }).click()
  check(await security.getByText('Isso não mostra que não há problemas.', { exact: false }).isVisible(), 'the checks of a category say how it was decided')
  check((await panel.getByTestId('health-outdated').textContent()).includes('o índice'), 'the report says what is newer than it')

  const signals = panel.getByTestId('health-signal')
  await signals.first().getByText('Evidências', { exact: true }).click()
  const first = await signals.first().textContent()
  check(first.includes('<img src=x') && first.includes('a.rs') && first.includes('evidência desatualizada') && first.includes('E mais 2.'), 'a signal shows its evidence, and its markup as text')
  check((await signals.locator('img, a').count()) === 0 && !(await page.evaluate(() => window.__lumeInjected)), 'a signal makes no image and no link')
  check((await signals.nth(1).textContent()).includes('De uma avaliação anterior'), 'a signal that was not confirmed says so')
  const changes = await panel.getByTestId('health-changes').textContent()
  check(changes.includes('Sinal novo') && changes.includes('Sem dados → Dados parciais'), 'the change since the previous evaluation is shown')
  check((await panel.getByTestId('health-history').textContent()).includes('altos ou críticos: 1'), 'the history is listed')

  for (const size of sizes) {
    await page.setViewportSize(size)
    const fits = await page.evaluate(() => {
      const main = document.querySelector('#main')
      const modes = document.querySelector('.segmented').getBoundingClientRect()
      const actions = document.querySelector('.topbar__end').getBoundingClientRect()
      return main.scrollWidth <= main.clientWidth && document.documentElement.scrollWidth <= window.innerWidth && modes.right <= actions.left && actions.right <= window.innerWidth
    })
    check(fits, `the health fits ${size.width}x${size.height}`)
  }

  await button(panel, 'Avaliar de novo').click()
  await panel.getByTestId('health-action-error').getByText('Já existe uma indexação em andamento.', { exact: true }).waitFor({ timeout: 8000 })
  check((await categories.count()) === 3, 'a refused evaluation keeps the report')
  await button(panel, 'Marcar como resolvido: Mudanças sem verificação').click()
  await panel.getByText('Ponto marcado como resolvido.', { exact: true }).waitFor({ timeout: 8000 })
  check((await panel.getByTestId('health-insight').count()) === 0, 'a resolved insight leaves the list')
  await button(panel, 'Avaliar de novo').click()
  await panel.getByText('Nada mudou desde a última avaliação.', { exact: true }).waitFor({ timeout: 8000 })

  const calls = await page.evaluate(() => window.__lumeHealthCalls)
  const inputs = (command) => calls.filter((call) => call.command === command).map((call) => call.input)
  check(inputs('project_health_evaluate').join() === [INPUT, INPUT, INPUT].join(), 'each evaluation names its project and nothing else')
  const resolved = inputs('project_health_resolve_insight').map((input) => JSON.parse(input))
  check(resolved.length === 1 && resolved[0].insightId === 'insight-1' && resolved[0].workspace === '/work/alpha', 'the resolve names its insight and project, once')
  await button(page, 'Ajustes').click()
}
