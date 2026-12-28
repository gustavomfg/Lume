/* global window, document */
// The undo part of `check-shell-ui.mjs`: what Construir shows when the protected undo worked, could not run, or was
// interrupted, and the separate choice of the undo without protection. The calls are kept in `window.__lumeUndoCalls`.

const KEPT = 'src/.lume-rollback-0123456789abcdef0123456789abcdef-main.rs.after'
const change = (id, path, base) => ({ id, workspace: '/work/alpha', path, status: 'applied', base, content: 'nova\n' })

/** What the journal holds when the page opens, and how the protected undo of each change ends. */
export const UNDO_STORE = {
  changes: [change('u1', 'src/main.rs', 'antiga\n'), change('u2', 'src/novo.rs', null), change('u3', 'src/lib.rs', 'antiga\n')],
  ends: {
    u1: { status: 'undone', retained: [KEPT] },
    u2: { undo: { outcome: 'workerMissing', moved: 'no' } },
    u3: { undo: { outcome: 'unknown', moved: 'yes' }, retained: [KEPT.replace('main', 'lib')] },
  },
}

/** Runs in the page after the general mock: it answers the undo's commands and leaves the others to that mock. */
export function installUndoMock(store) {
  const general = window.__TAURI_INTERNALS__.invoke
  const calls = (window.__lumeUndoCalls = [])
  window.__TAURI_INTERNALS__.invoke = async (command, payload) => {
    if (command === 'file_changes_list') return JSON.parse(JSON.stringify(store.changes))
    if (!command.startsWith('file_change_undo')) return general(command, payload)
    calls.push(`${command}:${payload.input}`)
    const found = store.changes.find((item) => item.id === payload.input)
    return { ...Object.assign(found, command === 'file_change_undo' ? store.ends[found.id] : { status: 'undone' }) }
  }
}

export async function undoFlow(page, check) {
  const press = (name) => page.getByRole('button', { name, exact: true }).click()
  await press('Construir')
  const items = page.getByTestId('applied-change')
  await items.first().waitFor({ timeout: 8000 })
  check((await items.count()) === 3, 'each applied change has its undo')
  check((await page.getByTestId('undo-unprotected').count()) === 0, 'the unprotected undo is not offered first')

  await press('Desfazer a alteração em src/main.rs')
  const closed = page.getByTestId('changes-closed')
  await closed.getByText('Desfeita', { exact: true }).waitFor({ timeout: 8000 })
  check((await closed.getByTestId('undo-retained').textContent()).includes(KEPT), 'an undone change names the file that stays')

  const lost = items.filter({ hasText: 'src/lib.rs' })
  await press('Desfazer a alteração em src/lib.rs')
  await lost.getByTestId('undo-attempt').waitFor({ timeout: 8000 })
  const words = await lost.textContent()
  check(words.includes('Resultado desconhecido') && words.includes('foi movido'), 'an interrupted undo is not a success')
  check(words.includes(KEPT.replace('main', 'lib')), 'an interrupted undo names the file it moved')
  check((await lost.getByTestId('undo-unprotected').count()) === 0, 'an undo that moved the file offers no unprotected one')

  const missing = items.filter({ hasText: 'src/novo.rs' })
  await press('Desfazer a alteração em src/novo.rs')
  await missing.getByTestId('undo-unprotected').waitFor({ timeout: 8000 })
  check((await missing.getByTestId('undo-attempt').textContent()).includes('não foi tocado'), 'an undo that could not run says that nothing changed')
  check(await page.evaluate(() => document.documentElement.scrollWidth <= document.documentElement.clientWidth), 'the undo notices fit the window')
  await press('Desfazer sem proteção a alteração em src/novo.rs')
  await missing.waitFor({ state: 'detached', timeout: 8000 })
  const calls = await page.evaluate(() => window.__lumeUndoCalls.join())
  check(
    calls === 'file_change_undo:u1,file_change_undo:u3,file_change_undo:u2,file_change_undo_unprotected:u2',
    `each press is one call that names its change (${calls})`,
  )
  await press('Ajustes')
}
