#!/usr/bin/env python3
"""Refresh the locked notices offline after cargo fetch --locked. See docs/DEPENDENCIES.md."""
import subprocess,sys
from pathlib import Path
sys.exit(subprocess.call([sys.executable,str(Path(__file__).with_name('audit_licenses.py')),'--refresh',*sys.argv[1:]]))
