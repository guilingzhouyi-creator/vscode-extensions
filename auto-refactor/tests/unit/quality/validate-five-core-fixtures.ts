/**
 * Module: Unit Test Fixtures — Five Core Architectural Governance Capabilities
 * File Path: tests/unit/quality/validate-five-core-fixtures.ts
 * Architecture Role: Isolated synthetic source fixture payloads used to exercise CPX-*, DAT-*,
 *   TST-*, DEP-*, ARCH-*, and nested-constant rules during sandboxed scan() verification.
 * Dependencies & Triggers: Imported exclusively by validate-five-core-capabilities.test.ts.
 * Responsibilities: Provide deterministic TypeScript fixture sources outside *.test.ts so test
 *   modernity scanners do not conflate fixture strings with live test declarations.
 * Exit Semantics & Design Rationale: Pure constant exports; zero filesystem side effects.
 */

export const FIVE_CORE_CONFIG = {
    analyzers: {
        constants: { enabled: true },
        complexity: { enabled: true },
        'data-architecture': { enabled: true },
        'test-modernity': { enabled: true },
        'dependency-layout': { enabled: true },
        architecture: {
            enabled: true,
            options: {
                enforceHeadless: true,
                flagMutableGlobalCoupling: true,
                flagConfigLeakage: true,
            },
        },
    },
};

export const COMPLEXITY_HOT_SOURCE = `
export function processHotItems(items: string[]) {
    for (const item of items) {
        const copy = new Array(100);
        require('fs').readFileSync('data.txt');
        void copy;
    }
}
`;

export const DATA_ARCH_ORDER_SOURCE = `
export class OrderController {
    async handleOrders(orders: any[], db: { query: (sql: string) => Promise<unknown> }) {
        for (const order of orders) {
            await db.query('SELECT * FROM items WHERE order_id = ' + order.id);
        }
        const all = await db.query('SELECT * FROM audit_logs');
        return all;
    }
}
`;

export const TEST_MODERNITY_SAMPLE_SOURCE = `
describe('UserService', () => {
    it.skip('orphaned test', () => {});
    it('tautological test', () => {
        expect(true).toBe(true);
    });
    it('mock only test', () => {
        const mockFn = jest.fn();
        mockFn();
        expect(mockFn).toHaveBeenCalled();
    });
});
`;

export const SERVICE_LAYOUT_SOURCE = `
import * as utils from './utils';
const DEFAULT_TIMEOUT = 5000;
export const TIMEOUT_MS = DEFAULT_TIMEOUT;

export function runService() {
    const heavy = require('heavy-lib');
    const endpoint = 'https://api.external-unmanaged.io/v1/pay';
    return { heavy, endpoint, utils };
}
`;

export const DOMAIN_ORDER_ENTITY_SOURCE = `
import * as vscode from 'vscode';
export class OrderEntity {
    constructor() {
        const host = process.env.API_HOST;
        void host;
        void vscode;
    }
}
export let mutableGlobalOrders: unknown[] = [];
`;
