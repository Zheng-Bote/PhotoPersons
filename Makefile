# PhotoPersons — Bau und Modelle auf macOS.
#
#   make                baut das Release-Binary und lädt fehlende Modelle
#   make build          nur bauen (Release; braucht Netz für ONNX Runtime)
#   make models         Modelle laden, vorhandene gegen die Prüfsumme prüfen
#   make models-verify  nur prüfen, nichts laden
#   make check          fmt, clippy und alle Tests
#   make fmt            Formatierung anwenden statt nur prüfen
#   make bench          Durchsatz der Pipeline messen (Median über 3 Läufe)
#   make run ARGS="detect"   Binary mit der Standard-Konfiguration starten
#   make clean          Build-Ausgaben entfernen; Modelle bleiben
#   make distclean      zusätzlich die Modelle entfernen
#
# Optionen:  BACKEND=metal|cpu   metal (CoreML) ist der Standard; siehe unten
#            CONFIG=<pfad>       Konfiguration für `make run` und `make bench`
#            REPEATS=<n>         Wiederholungen je Benchmark-Stufe (Vorgabe 3)
#
# Linux ist vorbereitet, aber nicht ausgebaut: Die Ziele unten brechen mit einer
# Meldung ab, die nennt, was dort noch fehlt.

SHELL := /bin/sh
.DEFAULT_GOAL := all

# --- Plattform -------------------------------------------------------------

UNAME_S := $(shell uname -s)
UNAME_M := $(shell uname -m)

SUPPORTED := 0

ifeq ($(UNAME_S),Darwin)
  SHA256 := shasum -a 256
  ifeq ($(UNAME_M),arm64)
    SUPPORTED := 1
    PLATFORM := macos-arm64
    TARGET ?= aarch64-apple-darwin
  else ifeq ($(UNAME_M),x86_64)
    SUPPORTED := 1
    PLATFORM := macos-x86_64
    TARGET ?= x86_64-apple-darwin
  else
    UNSUPPORTED_HINT := Unbekannte CPU unter macOS: $(UNAME_M)
  endif
else ifeq ($(UNAME_S),Linux)
  SHA256 := sha256sum
  PLATFORM := linux-$(UNAME_M)
  UNSUPPORTED_HINT := Linux ist noch nicht angebunden: Der Bau braucht dort eine eigene \
    Prüfung (glibc, .deb). Bis dahin baut `cargo build --release --workspace` das Binary, \
    `tools/package.sh` paketiert es.
else
  UNSUPPORTED_HINT := Unbekanntes System: $(UNAME_S)
endif

# --- Pfade und Modelle -----------------------------------------------------
#
# Die Modelle liegen nicht im Repository (constitution.md, Security 8) und
# werden auch nicht mitgeliefert (NOTICE, „Modellgewichte“). Deshalb steht hier
# neben jeder Quelle ihre Prüfsumme: Ein abgebrochener oder fremder Download
# darf nicht als Modell im Bestand landen.

MODEL_DIR := models
BIN := target/release/photopersons
CONFIG ?= photopersons.toml

# GPU-Backends sind Cargo-Features, also eine Entscheidung beim Bauen
# (ADR 0001). CoreML läuft auf Apple Silicon; gemessen auf acht Fotos:
# 1,94 s gegen 2,85 s auf der CPU, gleiche Treffer und gleiche Zuversichten.
# `BACKEND=cpu` baut portabel, wie es der Release-Workflow tut.
BACKEND ?= metal
REPEATS ?= 3

RETINAFACE := $(MODEL_DIR)/retinaface_r50.onnx
RETINAFACE_URL := https://huggingface.co/nakamura196/retinaface-r50-onnx/resolve/main/retinaface_r50.onnx
RETINAFACE_SHA := ea3f7d12894980d52d3fd7f3f5cab463d48e9cfbcc06f40616bdeeab3e3f31d1

ARCFACE := $(MODEL_DIR)/arcfaceresnet100-8.onnx
ARCFACE_URL := https://huggingface.co/onnxmodelzoo/arcfaceresnet100-8/resolve/main/arcfaceresnet100-8.onnx
ARCFACE_SHA := f3a6bc281e72f88862f5748b53be3d76b3b48f8f1ab1f4a537941bdc4e1b01da

# ONNX ist architekturunabhängig: Dieselben Gewichte laufen auf arm64 und
# x86_64. Die Architektur wählt das Cargo-Ziel, nicht das Modell.
MODELS := $(RETINAFACE) $(ARCFACE)

# Gemeinsame Rezepte. `$(1)` ist die Zieldatei, `$(2)` die Quelle, `$(3)` die
# Prüfsumme. Geladen wird in eine `.part`-Datei; erst nach der Prüfung wird sie
# umbenannt. Ein Fehlschlag hinterlässt damit nie eine Datei am Zielpfad.
define fetch_model
	@mkdir -p $(MODEL_DIR)
	@url='$(2)'; want='$(3)'; dest='$(1)'; part="$$dest.part"; \
	printf 'hole   %s\n' "$$dest"; \
	if ! curl -fL --retry 3 --retry-delay 2 --progress-bar -o "$$part" "$$url"; then \
		rm -f "$$part"; \
		printf '\nDownload fehlgeschlagen: %s\n' "$$url" >&2; \
		exit 1; \
	fi; \
	got=`$(SHA256) "$$part" | cut -d' ' -f1`; \
	if [ "$$got" != "$$want" ]; then \
		rm -f "$$part"; \
		printf '\nPrüfsumme falsch: %s\n  erwartet %s\n  bekommen %s\n' \
			"$$dest" "$$want" "$$got" >&2; \
		exit 1; \
	fi; \
	mv "$$part" "$$dest"; \
	printf 'ok     %s\n' "$$dest"
endef

define verify_model
	@if [ ! -f '$(1)' ]; then \
		printf 'fehlt  %s — `make models` laden\n' '$(1)' >&2; \
		exit 1; \
	fi; \
	got=`$(SHA256) '$(1)' | cut -d' ' -f1`; \
	if [ "$$got" != '$(2)' ]; then \
		printf 'falsch %s\n  erwartet %s\n  bekommen %s\n' '$(1)' '$(2)' "$$got" >&2; \
		exit 1; \
	fi; \
	printf 'ok     %s\n' '$(1)'
endef

# --- Ziele -----------------------------------------------------------------

.PHONY: all platform-check build models models-verify models-force check fmt \
        bench run clean distclean help

all: platform-check build models

platform-check:
ifneq ($(SUPPORTED),1)
	@printf 'Dieses Makefile kennt nur macOS (arm64, x86_64).\n%s\n' '$(UNSUPPORTED_HINT)' >&2
	@exit 2
endif

# ONNX Runtime wird beim Bauen aus dem `ort`-Cache bezogen; ohne Netz bricht der
# Bau ab (docs/adr/0001). Das ist kein Fehler dieses Makefiles.
build: platform-check
ifeq ($(BACKEND),metal)
	cargo build --release -p photopersons-cli --features photopersons-adapter-vision/coreml
else
	cargo build --release --workspace
endif

models: platform-check $(MODELS)
	$(call verify_model,$(RETINAFACE),$(RETINAFACE_SHA))
	$(call verify_model,$(ARCFACE),$(ARCFACE_SHA))

models-verify: platform-check
	$(call verify_model,$(RETINAFACE),$(RETINAFACE_SHA))
	$(call verify_model,$(ARCFACE),$(ARCFACE_SHA))

# Erneut laden, auch wenn die Datei schon da ist.
models-force: platform-check
	@rm -f $(RETINAFACE) $(ARCFACE)
	@$(MAKE) --no-print-directory models

$(RETINAFACE):
	$(call fetch_model,$@,$(RETINAFACE_URL),$(RETINAFACE_SHA))

$(ARCFACE):
	$(call fetch_model,$@,$(ARCFACE_URL),$(ARCFACE_SHA))

check: platform-check
	cargo fmt --all -- --check
	cargo clippy --workspace --all-targets -- -D warnings
	cargo test --workspace --all-targets

fmt: platform-check
	cargo fmt --all

# Durchsatz der Pipeline über einen festen Eingabesatz. Ohne `make models`
# werden `detect` und `embed` übersprungen und der Grund genannt — das ist ein
# Ergebnis, kein Fehler. Zwei Zahlen sind nur vergleichbar, wenn Bauart,
# Backend und Modelle gleich sind; der Kopf der Ausgabe nennt sie.
bench: platform-check
ifeq ($(BACKEND),metal)
	cargo run --release -p photopersons-bench --features coreml -- \
		--config $(CONFIG) --repeats $(REPEATS)
else
	cargo run --release -p photopersons-bench -- --config $(CONFIG) --repeats $(REPEATS)
endif

run: platform-check build
	./$(BIN) --config $(CONFIG) $(ARGS)

clean:
	cargo clean

distclean: clean
	rm -rf $(MODEL_DIR)

help:
	@sed -n '2,19p' Makefile | sed 's/^# \{0,1\}//'
