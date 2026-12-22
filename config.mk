# Build configuration, included by the Makefile.

APP    = oxel-demo
TOOL   = oxel
PREFIX ?= /usr/local
CARGO  ?= cargo
# Sweep target/ above this many GiB, allowing for feature builds and release binaries.
TARGET_MAX ?= 7
