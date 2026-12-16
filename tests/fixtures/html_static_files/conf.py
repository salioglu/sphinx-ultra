project = 'Static Files'
release = '0.9'
html_theme = 'basic'
exclude_patterns = ['skip-me.*', 'nested/omit.txt']
html_static_path = ['_static', 'missing_static', 'assets/extra.css']
html_extra_path = ['_extra', 'missing_extra']
html_css_files = [
    'site.css',
    ('print.css', {'media': 'print'}),
    ('late.css', {'priority': 900}),
    ('early.css', {'priority': 100, 'title': 'Early <one>'}),
    'https://example.org/remote.css',
]
html_js_files = [
    'site.js',
    ('deferred.js', {'defer': 'defer'}),
    ('module.js', {'type': 'module', 'priority': 150}),
    ('https://example.org/remote.js', {'async': 'async', 'crossorigin': 'anonymous'}),
    (None, {'body': 'var inlineFixture = "<1 & 2>";'}),
]
html_logo = '_static/logo.png'
html_favicon = '_static/favicon.ico'
html_copy_source = False
html_show_copyright = False
html_show_sphinx = False
html_use_index = False
html_domain_indices = False
