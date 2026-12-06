// Tipos del contrato IPC. Se mantienen alineados con crates/arka-db-contract (serde camelCase).
// En una entrega posterior se generarán desde Rust para eliminar la duplicación manual.

export type MessageKind = 'query' | 'command'

export interface DispatchRequest {
  kind: MessageKind
  messageType: string
  payload: unknown
}

export interface ErrorDto {
  code: string
  message: string
  details?: Record<string, string>
}

export interface StreamEvent {
  kind: string
  payload: unknown
}

export interface PingOutput {
  app: string
  version: string
  contract: string
  instanceId: string
  nowUnixMs: number
  implementedEngines: number
}
