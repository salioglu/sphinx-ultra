project = 'User Templates'
version = '3.1'
release = '3.1.4'
html_short_title = 'Templates'
html_show_copyright = False
templates_path = ['_templates']
html_sidebars = {
    '**': ['about.html', 'customnav.html', 'relations.html', 'searchfield.html'],
    'index': ['about.html', 'navigation.html', 'customnav.html'],
    'notes/*': ['searchfield.html'],
    'bare': [],
}
html_context = {
    'ctx_string': 'from <html_context> & co',
    'ctx_number': 42,
    'ctx_flag': True,
    'ctx_none': None,
    'ctx_list': ['one', 'two', 'three'],
    'ctx_dict': {'zeta': 1, 'alpha': 2},
    'theme_description': 'Set through html_context.',
}
