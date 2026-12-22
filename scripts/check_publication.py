#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Run the publication checks against a recursive checkout and a fresh site."""
import json

import audit_receipts
import audit_release


if __name__ == '__main__':
    for check in (audit_receipts.check, audit_release.inventory, audit_release.archives, audit_release.site):
        print(json.dumps({'check': check.__module__ + '.' + check.__name__, **check()}, sort_keys=True))
