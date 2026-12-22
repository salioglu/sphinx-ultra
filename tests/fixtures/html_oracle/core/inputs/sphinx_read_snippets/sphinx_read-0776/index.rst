.. code-block:: pycon

   >>> values = [1, 2,
   ...           3]
   >>> print(values)
   [1, 2, 3]
   >>> 1 / 0
   Traceback (most recent call last):
     File "<stdin>", line 1, in <module>
   ZeroDivisionError: division by zero
   >>> raise KeyboardInterrupt
   KeyboardInterrupt
   >>> while True: pass
   ...
   Traceback (most recent call last):
     File "<stdin>", line 1, in <module>
   KeyboardInterrupt
   >>> def f():
   ...     return "text"
   ...
   >>> f(
     File "<stdin>", line 1
       f(
        ^
   SyntaxError: '(' was never closed
   >>>

.. code-block:: pytb

   Traceback (most recent call last):
     File "example.py", line 3, in <module>
       main()
       ~~~~^^
     File "example.py", line 2, in main
       raise ValueError("bad value")
   ValueError: bad value

   The above exception was the direct cause of the following exception:

   Traceback (most recent call last):
     File "example.py", line 5, in <module>
       handle()
       ...
   RuntimeError

   During handling of the above exception, another exception occurred:

   Traceback (most recent call last):
     File "example.py", line 7
       x = (
           ^
   SyntaxError: '(' was never closed
   Other output between tracebacks.
     File "headerless.py", line 1
       call(
   SyntaxError: no header line

   Traceback (most recent call last):
     ...
   ValueError: elided frames

A block in the default language that starts with a prompt:

.. code-block::

   >>> 1 + 1
   2
