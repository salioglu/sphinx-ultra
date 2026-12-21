project = 'Template Constructs'
copyright = []
release = '1.0'
html_theme = 'basic'
templates_path = ['_templates', '_templates_low']
html_sidebars = {'**': ['localtoc.html', 'fixturenav.html']}
html_context = {
    'html_tag': '<html lang="en" data-fixture="html_tag">',
    'ctx_name': 'reader',
    'ctx_count': 2,
}
