# Build configuration, included by the Makefile.

APP    = oxel-demo
TOOL   = oxel
PREFIX ?= /usr/local
CARGO  ?= cargo
# The size target/ may reach before a build sweeps it, in GiB.
TARGET_MAX ?= 6
