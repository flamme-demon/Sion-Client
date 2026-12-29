#!/usr/bin/env python3
"""Anchored library: real clicks on two boards at the top, without an account or anything
sent.
"""
import importlib.util
import os
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location('feedback', ROOT / 'build-scripts/check-gpui-feedback.py')
assert spec is not None and spec.loader is not None
feedback = importlib.util.module_from_spec(spec)
spec.loader.exec_module(feedback)


def exercise(window, process, log, destination):
    f = feedback.Fixture(window, process, log, destination)

    def layout():
        return f.load('preview-layout.json')

    def library():
        return f.status()['board_library']

    panels = ['memeboard', 'soundboard']
    f.wait(lambda: all('browse-' + name in layout() for name in panels),
           'Parcourir absent des boards en haut')
    if log.stem.endswith('-en'):
        f.xdo('windowsize', '--sync', window, 1100, 750)
        f.wait(lambda: layout()['soundboard'][2] < 530, 'Bande étroite non rendue')
    f.capture(log.stem + '-chat')
    before = layout()
    for key in ('board-voices-tab', 'add-soundboard', 'add-memeboard'):
        assert key in before, key
    for kind in ('sound', 'meme'):
        x, y, w, h = before[kind + 'board']
        left, top, width, height = before[f'board-card-${kind}-stack-0']
        assert x <= left and left + width <= x + w and y <= top and top + height <= y + h, kind
    f.click('composer-input')
    f.key('ctrl+a')
    f.xdo('type', '--window', window, '--clearmodifiers', 'Brouillon')
    f.wait(lambda: f.status()['composer'] == 'Brouillon', 'Brouillon non saisi')
    row = None
    for name in panels:
        f.click('browse-' + name)
        f.wait(lambda: 'library-open-' + name in layout(), 'Ouverture : ' + name)
        view = layout()
        for p in panels:
            assert view[p] == before[p], (p, view[p], before[p])
        assert all(abs(a - b) <= 2 for a, b in zip(view['library-open-' + name], before['chat']))
        assert 'library-return' in view
        f.capture(log.stem + '-' + name)
        assert library()['query'] == ''
        if name == 'memeboard':
            f.xdo('type', '--window', window, '--clearmodifiers', 'Jeux')
            f.wait(lambda: library()['query'] == 'Jeux', 'Recherche non focalisée')
            x, y, w, h = view['library-open-memeboard']
            f.point(x + w / 2, y + h / 2)
            f.xdo('click', '--repeat', 7, '--delay', 90, 5)
            f.wait(lambda: library()['row'] > 0, 'Grille non défilable')
            row = library()['row']
    f.key('Escape')
    f.wait(lambda: 'library-return' not in layout(), 'Échap ne restaure pas le chat')
    assert all(p in layout() for p in panels)
    assert f.status()['composer'] == 'Brouillon'
    f.click('browse-memeboard')
    f.wait(lambda: 'library-open-memeboard' in layout(), 'Réouverture')
    assert library()['query'] == 'Jeux' and library()['row'] == row, (row, library())
    f.click('library-return')
    f.wait(lambda: 'library-return' not in layout(), 'Retour au salon')
    after = layout()['chat']
    f.wait(lambda: layout()['chat'] == before['chat'], f"Chat déplacé : {before['chat']} → {after}")
    print(log.stem, ': ouverture, géométrie, recherche, défilement, brouillon, Échap et retour OK')


if __name__ == '__main__':
    assert os.environ.get('SION_GPUI_HEADLESS') == '1', 'Affichage privé requis'
    destination = ROOT / 'sion-gpui/artifacts/board-library'
    destination.mkdir(parents=True, exist_ok=True)
    for name in ('parity-boards-top', 'parity-boards-top-en'):
        feedback.ui.run_scenario(ROOT / 'src-tauri/target/debug/sion-gpui', destination, name,
                                 exercise=exercise)
