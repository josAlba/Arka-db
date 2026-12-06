import { invoke } from '@tauri-apps/api/core'

import type { DispatchRequest, ErrorDto, PingOutput } from './contract'

export class IpcError extends Error {
  readonly code: string
  readonly details: Record<string, string>

  constructor(code: string, message: string, details: Record<string, string> = {}) {
    super(message)
    this.name = 'IpcError'
    this.code = code
    this.details = details
  }

  static from(value: unknown): IpcError {
    if (value instanceof IpcError) return value

    if (typeof value === 'object' && value !== null) {
      const candidate = value as Partial<ErrorDto>
      if (typeof candidate.code === 'string' && typeof candidate.message === 'string') {
        return new IpcError(candidate.code, candidate.message, candidate.details ?? {})
      }
    }

    return new IpcError('ipc.unknown', 'El motor devolvió un error inesperado')
  }
}

/** `true` dentro de la webview de Tauri; `false` al abrir `pnpm dev` en un navegador. */
export function isTauri(): boolean {
  if (typeof window === 'undefined') return false
  return '__TAURI_INTERNALS__' in window
}

export async function dispatch<T>(request: DispatchRequest): Promise<T> {
  if (!isTauri()) {
    throw new IpcError(
      'ipc.not-tauri',
      'El motor solo está disponible dentro de la app Tauri',
    )
  }

  try {
    return await invoke<T>('dispatch', { request })
  } catch (error) {
    throw IpcError.from(error)
  }
}

export function ping(): Promise<PingOutput> {
  return dispatch<PingOutput>({
    kind: 'query',
    messageType: 'system.ping',
    payload: null,
  })
}
