// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 gustavohpinheiro

export const MAX_FRAME = 64 * 1024;
export const MAX_PER_MINUTE = 120;
export const ROOM_TTL = 90 * 24 * 60 * 60 * 1000;
export const MAX_BACKUP_BYTES = 600 * 1024;
export const MIN_BACKUP_BYTES = 61;
export const BACKUP_TTL = 180 * 24 * 60 * 60;
export const BACKUP_TOUCH_WINDOW = 24 * 60 * 60;
export const MAX_BACKUP_ROWS = 200000;
export const MAX_BACKUP_TOTAL_BYTES = 400 * 1024 * 1024;
export const MAX_BACKUP_IP_DAILY_IDS = 5;
export const MAX_BACKUP_IP_DAILY_BYTES = 2 * 1024 * 1024;
export const MAX_BACKUP_GLOBAL_DAILY_BYTES = 20 * 1024 * 1024;

// Contas e gavetas (reaproveitam o D1 do backup e o teto global)
export const MAX_ACCOUNT_ENVELOPE_BYTES = 128 * 1024;
export const MAX_DRAWER_BYTES = MAX_BACKUP_BYTES;
export const MAX_ACCOUNT_TOTAL_BYTES = 8 * 1024 * 1024;
export const MAX_ACCOUNT_DRAWERS = 20;
export const MAX_DRAWER_HISTORY_PER_DRAWER = 10;
export const DRAWER_HISTORY_TTL = 30 * 24 * 60 * 60;
export const MAX_ACCOUNT_IP_DAILY_READS = 120;
export const MAX_ACCOUNT_IP_DAILY_ACCOUNTS = 10;
export const MAX_ACCOUNT_IP_DAILY_BYTES = 8 * 1024 * 1024;
export const MAX_ACCOUNT_IP_DAILY_FAILS = 25;
export const ACCOUNT_FAIL_WINDOW_SECS = 300;
export const ACCOUNT_FAIL_THRESHOLD = 30;
export const ACCOUNT_FAIL_STEP_MS = 40;
export const ACCOUNT_FAIL_MAX_DELAY_MS = 2000;
export const ACCOUNT_AUTH_FLOOR_MS = 25;
