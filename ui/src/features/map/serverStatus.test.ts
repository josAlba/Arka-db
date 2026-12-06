import { describe, expect, it } from 'vitest'

import {
  SERVER_STATUSES,
  isStatusActionable,
  statusLabel,
} from './serverStatus'

describe('F-03.4 estado del servidor', () => {
  it('etiqueta los nueve estados en español, sin depender solo del color', () => {
    expect(SERVER_STATUSES).toHaveLength(9)
    for (const status of SERVER_STATUSES) {
      expect(statusLabel(status).length).toBeGreaterThan(0)
    }
  })

  it('distingue consulta en curso, error y solo lectura', () => {
    expect(statusLabel('querying')).toBe('Consultando')
    expect(statusLabel('error')).toBe('Con error')
    expect(statusLabel('read-only')).toBe('Solo lectura')
  })

  it('marca como no accionables los estados transitorios o caídos', () => {
    expect(isStatusActionable('online')).toBe(true)
    expect(isStatusActionable('connecting')).toBe(false)
    expect(isStatusActionable('offline')).toBe(false)
  })
})
