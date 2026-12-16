import React from 'react';
import { createRoot } from 'react-dom/client';
import 'antd/dist/reset.css';
import './style.css';
import AppErrorBoundary from './app/AppErrorBoundary';
import App from './app/App';

createRoot(document.getElementById('root')).render(
  <AppErrorBoundary>
    <App />
  </AppErrorBoundary>,
);
