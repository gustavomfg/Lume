/* global window, document */
// The library part of `check-shell-ui.mjs`: the mocked replies of its commands, and the flow over Conversas, Memória, the
// projects of the sidebar, the suggestion a person writes and the cancel of the model list. The mock holds a small store,
// so a delete or a new memory changes what the next read returns. The calls are kept in `window.__lumeLibraryCalls`.

const ALPHA = '/work/alpha'
const DATE = '2026-12-20T12:00:00.000Z'
// An answer is untrusted text: its markup, its link and its image must stay text.
const ANSWER = 'Um **achado**.\n\n<script>window.__lumeInjected = true</script>\n\n[site](https://evil.invalid/) ![x](https://evil.invalid/x.png)\n\n```lume-memories\n[]\n```'

/** What the mocked shell holds when the page opens. */
export const LIBRARY_STORE = {
  conversations: Array.from({ length: 31 }, (_, index) => ({
    id: `conv-${index + 1}`,
    title: index === 0 ? 'Onde fica o parser?' : `Pergunta ${index + 1}`,
    workspace: ALPHA,
    createdAt: DATE,
    updatedAt: DATE,
  })),
  messages: Array.from({ length: 12 }, (_, index) => ({
    id: `msg-${index + 1}`,
    conversationId: 'conv-1',
    role: 'assistant',
    content: ANSWER,
    metadata: JSON.stringify({
      question: `Pergunta salva ${index + 1}`,
      agents: [
        { mode: 'review', name: 'Revisão', model: 'openai/gpt-4o', answer: ANSWER },
        { mode: 'docs', name: 'Documentação', model: 'openai/gpt-4o', answer: 'Um texto.' },
      ],
    }),
    createdAt: DATE,
  })),
  memories: [],
}

/** Runs in the page after the general mock: it answers the library's commands and leaves the others to that mock. */
export function installLibraryMock(store) {
  const general = window.__TAURI_INTERNALS__.invoke
  const calls = (window.__lumeLibraryCalls = [])
  let projects = null
  let releaseModels = null
  const memory = (input) => ({
    id: `memory-${store.memories.length + 1}`,
    workspaceId: input.workspace,
    conversationId: null,
    kind: input.kind,
    scope: 'workspace',
    status: 'candidate',
    content: input.content,
    confidence: 60,
    sourceType: 'manual',
    sourceId: null,
    createdAt: '2026-12-20T12:00:00.000Z',
    updatedAt: '2026-12-20T12:00:00.000Z',
    lastConfirmedAt: null,
    lastUsedAt: null,
    useCount: 0,
  })
  const suggestions = []
  const replies = {
    conversations_list(input) {
      const items = store.conversations.filter((item) => item.workspace === input.workspace)
      const from = input.cursor ? items.findIndex((item) => item.id === input.cursor.id) + 1 : 0
      const page = items.slice(from, from + input.limit)
      const hasMore = from + input.limit < items.length
      const last = page.at(-1)
      return { items: page, hasMore, nextCursor: hasMore ? { updatedAt: last.updatedAt, id: last.id } : null }
    },
    conversation_messages(input) {
      const items = store.messages.filter((item) => item.conversationId === input.conversationId)
      const end = items.length - input.offset
      return { items: items.slice(Math.max(0, end - input.limit), end), hasMore: end > input.limit }
    },
    conversations_delete(id) {
      store.conversations = store.conversations.filter((item) => item.id !== id)
      return null
    },
    brain_extract: (input) => ({ memories: [memory({ workspace: '/work/alpha', kind: 'fact', content: 'x' })], content: input.content }),
    brain_list(input) {
      const items = store.memories.filter((item) => !input.status || item.status === input.status)
      return { items: items.slice(input.offset, input.offset + input.limit), hasMore: false }
    },
    brain_create(input) {
      store.memories.unshift(memory(input))
      return store.memories[0]
    },
    brain_update({ memoryId, workspace, ...change }) {
      const found = store.memories.find((item) => item.id === memoryId && item.workspaceId === workspace)
      return Object.assign(found, change)
    },
    brain_delete(input) {
      store.memories = store.memories.filter((item) => item.id !== input.memoryId)
      return null
    },
    suggestions_list: () => suggestions,
    suggestions_create(input) {
      const suggestion = {
        id: 's1', workspaceId: input.workspace, conversationId: 'conv-2', title: input.title, description: input.description,
        reasoning: 'Escrita por você, sem análise do código.', category: input.category, severity: input.severity,
        affectedFiles: input.affectedFiles, proposedChanges: '', expectedBenefits: [], complexity: 'medium', risk: 'medium',
        evidence: [], confidence: 60, source: 'Manual', responsible: 'Você', status: 'new', history: [],
        createdAt: '2026-12-20T12:00:00.000Z', updatedAt: '2026-12-20T12:00:00.000Z',
      }
      suggestions.push(suggestion)
      return suggestion
    },
    // The contract refuses a null result: the page must leave it out.
    suggestions_status(input) {
      if (input.result === null) throw { code: 'invalid-input', message: 'O pedido é inválido.' }
      return Object.assign(suggestions[0], { status: input.status })
    },
  }
  window.__TAURI_INTERNALS__.invoke = async (command, payload) => {
    if (command === 'models_list') {
      return new Promise((_, reject) => {
        releaseModels = () => reject({ code: 'models-cancelled', message: 'A busca da lista de modelos foi cancelada.' })
      })
    }
    if (command === 'models_list_cancel') {
      calls.push({ command, payload })
      releaseModels?.()
      return null
    }
    if (command === 'workspace_set_favorite' || command === 'workspace_remove') {
      calls.push({ command, payload })
      projects ??= (await general('workspaces_list', { input: { limit: 500 } })).items
      const { input } = payload
      projects =
        command === 'workspace_remove'
          ? projects.filter((project) => project.path !== input)
          : projects.map((project) => (project.path === input.workspace ? { ...project, favorite: input.favorite } : project))
      return null
    }
    if (command === 'workspaces_list' && projects) return { items: projects, hasMore: false, nextCursor: null }
    if (!replies[command]) return general(command, payload)
    calls.push({ command, payload })
    return JSON.parse(JSON.stringify(replies[command](payload.input)))
  }
}

export async function libraryFlow(page, check) {
  const inputs = (command) =>
    page.evaluate((name) => window.__lumeLibraryCalls.filter((call) => call.command === name).map((call) => call.payload.input), command)
  const button = (scope, name) => scope.getByRole('button', { name, exact: true })
  await conversations(page, check, inputs, button)
  await memories(page, check, inputs, button)
  await writtenSuggestion(page, check, inputs, button)
  await projectControls(page, check, inputs)
  await cancelledModels(page, check, button)
  // The checks that follow read a fresh window, with every project, on Ajustes.
  await page.reload()
  await button(page, 'Ajustes').click()
}

async function conversations(page, check, inputs, button) {
  await button(page, 'Conversas').click()
  const area = page.getByTestId('conversations')
  const rows = area.getByTestId('conversation')
  await rows.first().waitFor({ timeout: 8000 })
  check((await rows.count()) === 30, 'Conversas shows one page')
  check((await inputs('conversations_list'))[0].workspace === ALPHA, 'the list is asked for the current project')
  await button(area, 'Carregar mais').click()
  await rows.nth(30).waitFor({ timeout: 8000 })
  check((await button(area, 'Carregar mais').count()) === 0, 'the last page offers no other')

  await button(area, 'Abrir Onde fica o parser?').click()
  const messages = area.getByTestId('saved-message')
  await messages.first().waitFor({ timeout: 8000 })
  check((await messages.count()) === 10, 'a conversation opens on its newest messages')
  const answers = messages.last().getByTestId('saved-answer')
  check((await answers.count()) === 2, 'each agent keeps its own answer')
  check((await answers.first().locator('strong').textContent()) === 'achado', 'a saved answer is drawn as Markdown')
  check((await answers.first().locator('a, img, script').count()) === 0, 'a saved answer has no link, image or script')
  check((await page.evaluate(() => window.__lumeInjected)) === undefined, 'nothing in a saved answer runs')
  await button(area, 'Carregar mensagens anteriores').click()
  await messages.nth(11).waitFor({ timeout: 8000 })
  check((await area.locator('.msg-user').first().textContent()) === 'Pergunta salva 1', 'the older messages come first')
  await messages.last().getByTestId('extract-memories').click()
  await messages.last().getByText('1 memória espera sua aprovação em Memória.', { exact: true }).waitFor({ timeout: 8000 })

  await area.getByTestId('conversation-continue').click()
  const resumed = page.getByTestId('chat-resumed')
  await resumed.waitFor({ timeout: 8000 })
  check((await resumed.textContent()).includes('O modelo não recebe as mensagens anteriores'), 'a continued conversation says what is not sent')

  await button(page, 'Conversas').click()
  await rows.first().waitFor({ timeout: 8000 })
  await button(area, 'Apagar Onde fica o parser?').click()
  const confirm = area.getByTestId('confirm')
  await confirm.waitFor({ timeout: 8000 })
  check((await inputs('conversations_delete')).length === 0, 'the first press deletes nothing')
  await page.waitForFunction(() => document.activeElement?.id === 'delete-conv-1-back')
  await page.keyboard.press('Escape')
  await confirm.waitFor({ state: 'detached', timeout: 8000 })
  await button(area, 'Apagar Onde fica o parser?').click()
  await confirm.getByTestId('confirm-yes').click()
  await area.getByText('Conversa apagada.', { exact: true }).waitFor({ timeout: 8000 })
  check((await inputs('conversations_delete')).join() === 'conv-1', 'the confirmed delete names its conversation, once')
  check((await area.getByText('Onde fica o parser?', { exact: true }).count()) === 0, 'the deleted conversation leaves the list')
  await button(page, 'Revisar').click()
  await page.getByTestId('chat').waitFor({ timeout: 8000 })
  check((await resumed.count()) === 0, 'the chat forgets the deleted conversation')
}

async function memories(page, check, inputs, button) {
  await button(page, 'Memória').click()
  const area = page.getByTestId('memory')
  await area.getByTestId('memory-empty').waitFor({ timeout: 8000 })
  check((await area.getByTestId('memory-local').textContent()).includes('não envia memórias ao modelo'), 'Memória says that nothing is sent')
  await button(area, 'Nova memória').click()
  await area.locator('#memory-content').fill('Usamos SQLite.')
  await button(area, 'Salvar memória').click()
  const item = area.getByTestId('memory-item')
  await item.waitFor({ timeout: 8000 })
  check(JSON.stringify((await inputs('brain_create'))[0]) === JSON.stringify({ kind: 'fact', content: 'Usamos SQLite.', workspace: ALPHA }), 'a memory is sent with its project')
  await button(item, 'Ativar').click()
  await item.getByText('Ativa', { exact: true }).waitFor({ timeout: 8000 })
  await button(item, 'Editar').click()
  await area.locator('#memory-content').fill('Usamos SQLite 3.')
  await button(area, 'Salvar memória').click()
  await item.getByText('Usamos SQLite 3.', { exact: true }).waitFor({ timeout: 8000 })
  await button(item, 'Apagar').click()
  check((await inputs('brain_delete')).length === 0, 'the first press deletes no memory')
  await item.getByTestId('confirm-yes').click()
  await area.getByTestId('memory-empty').waitFor({ timeout: 8000 })
}

async function writtenSuggestion(page, check, inputs, button) {
  await button(page, 'Revisar').click()
  await page.getByTestId('open-suggestions').click()
  const area = page.getByTestId('suggestions')
  await button(area, 'Escrever sugestão').click()
  await area.locator('#sugg-title').fill('Testar o parser')
  await area.locator('#sugg-description').fill('Falta um teste.')
  await area.locator('#sugg-files').fill('src/main.rs\n\n')
  await button(area, 'Salvar sugestão').click()
  const row = area.getByTestId('suggestion')
  await row.waitFor({ timeout: 8000 })
  check((await row.textContent()).includes('Escrita por você'), 'a written suggestion says who wrote it')
  check((await inputs('suggestions_create'))[0].affectedFiles.join() === 'src/main.rs', 'only the lines with text are files')
  await button(row, 'Detalhes').click()
  await button(row, 'Aceitar').click()
  await row.getByText('Aceita', { exact: true }).waitFor({ timeout: 8000 })
}

async function projectControls(page, check, inputs) {
  const project = (name) => page.locator('.project', { has: page.locator('.project__name', { hasText: name }) })
  await project('gamma').getByTestId('project-favorite').click()
  await project('gamma').locator('.project__tag').waitFor({ timeout: 8000 })
  check((await project('gamma').getByTestId('project-favorite').getAttribute('aria-pressed')) === 'true', 'the star is pressed for a favourite')
  await project('gamma').getByTestId('project-remove').click()
  const confirm = project('gamma').getByTestId('confirm')
  await confirm.waitFor({ timeout: 8000 })
  const words = await confirm.textContent()
  check(words.includes('Os arquivos no disco não são tocados') && words.includes('são apagados'), 'the removal says what stays and what goes')
  check((await inputs('workspace_remove')).length === 0, 'the first press removes nothing')
  const right = await page.evaluate(() => {
    const box = (selector) => document.querySelector(selector).getBoundingClientRect()
    return { confirm: box('.project .confirm').right, sidebar: box('.sidebar').right }
  })
  check(right.confirm <= right.sidebar, 'the confirmation fits the sidebar')
  await confirm.getByTestId('confirm-yes').click()
  await project('gamma').waitFor({ state: 'detached', timeout: 8000 })
  check((await inputs('workspace_remove')).join() === '/work/gamma', 'the removal names its project, once')
}

async function cancelledModels(page, check, button) {
  await button(page, 'Ajustes').click()
  await page.getByTestId('models-cancel').click()
  await page.getByTestId('models-fallback').waitFor({ timeout: 8000 })
  check(
    (await page.getByTestId('models-fallback').textContent()).includes('foi cancelada'),
    'a cancelled model list leaves the field to type the id',
  )
}
