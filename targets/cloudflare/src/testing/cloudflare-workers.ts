/** Test stand-in for the `cloudflare:workers` module (aliased in vitest.config.ts). */
export class DurableObject<E = unknown> {
  constructor(
    protected readonly ctx: DurableObjectState,
    protected readonly env: E,
  ) {}
}
