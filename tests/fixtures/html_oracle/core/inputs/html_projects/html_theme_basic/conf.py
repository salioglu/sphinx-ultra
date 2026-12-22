project = 'Basic Theme'
copyright = ['2019, First Author', '2020-2021, Second <Author> & Co']
version = '2.0'
release = '2.0.1'
html_theme = 'basic'
html_short_title = 'Basic <short>'
html_theme_options = {
    'sidebarwidth': 300,
    'body_min_width': '20em',
    'body_max_width': 'none',
    'navigation_with_keys': True,
    'enable_search_shortcuts': 'false',
    'globaltoc_collapse': False,
    'globaltoc_includehidden': True,
    'globaltoc_maxdepth': 2,
}
html_sidebars = {
    'index': ['globaltoc.html', 'searchbox.html'],
    'topics/*': ['localtoc.html', 'relations.html', 'sourcelink.html', 'globaltoc.html'],
}
